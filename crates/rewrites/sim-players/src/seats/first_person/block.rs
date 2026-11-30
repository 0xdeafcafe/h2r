//! The first-person block store: `[0x4e9bc8]`, `0x20cc` bytes per local user.
//!
//! The retail block is one flat record per user. It holds the unit and
//! selection the user's view is built from, two weapon slots of `0x1010`
//! bytes each, and the filtered seat axes. Its fields are typed here at the
//! offsets the phase reads (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Players,
//! input, camera, first person"); the bytes no port reads yet stay in the
//! image, so an import and an export round-trip the whole record.
//!
//! ```text
//! block  +0x0000  flags (u32)        bit 0 on, bit 1 blend palettes, bit 2 node seen
//!        +0x0004  unit handle        -1 none
//!        +0x0008  model selection
//!        +0x000c  slot 0   +0x1010 per slot, two slots
//!        +0x202c  the block timer    (elapsed, duration, _, flags)
//!        +0x2030  axis filter out    two floats, +0x2034
//!        +0x2040  rolled axes        two floats, +0x2044
//!        +0x2050  seat inputs        float
//!        +0x2058  roll, +0x205c pitch
//!        +0x2094  the unit's node
//!        +0x2098  13 words: scale, 3x3 rotation (identity: words 0, 1, 5, 9)
//! slot   +0x0000  flags (u32)        bit 0 on, 1 transform seen, 2 node seen
//!        +0x0004  state              the weapon id, -1 none
//!        +0x0008  animation manager  (typed by `animation_manager`)
//!        +0x006c  crossfade timer    ([`PoseBlend`])
//!        +0x0084  clip name
//!        +0x0098  channel, +0x00b8 channel
//!        +0x00a0  wanted clip, +0x00b0 near or far scale, +0x00d4 phase
//!        +0x00d8, +0x00dc, +0x00e0  track ids
//!        +0x00e4  damped position, +0x00e8 its velocity
//!        +0x00ec  idle timer (u16), +0x00ee its limit (u16)
//!        +0x00f0  end counter (u16), +0x00f2 cooldown (u16)
//!        +0x0300  node count, +0x0304
//!        +0x02fc  node (u16), +0x02fe flagged clip (u16)
//! ```

use super::PoseBlend;

/// Local users.
pub const USERS: usize = 4;
/// Bytes per user.
pub const BLOCK_SIZE: usize = 0x20cc;
/// Weapon slots per user.
pub const SLOTS: usize = 2;
/// Bytes per slot.
pub const SLOT_SIZE: usize = 0x1010;
/// The first slot's offset in the block.
pub const SLOT_BASE: usize = 0xc;
/// A handle or id word that names nothing.
pub const NONE: u32 = u32::MAX;

/// The block's flag bits.
pub mod flag {
    pub const ON: u32 = 1;
    pub const BLEND: u32 = 2;
    pub const NODE: u32 = 4;
}

/// The slot's flag bits.
pub mod slot_flag {
    pub const ON: u32 = 1;
    pub const TRANSFORM: u32 = 2;
    pub const NODE: u32 = 4;
}

mod at {
    pub const FLAGS: usize = 0;
    pub const UNIT: usize = 4;
    pub const SELECTION: usize = 8;
    pub const TIMER: usize = 0x202c;
    pub const FILTER: [usize; 2] = [0x2030, 0x2034];
    pub const ROLLED: [usize; 2] = [0x2040, 0x2044];
    pub const INPUTS: usize = 0x2050;
    pub const ROLL: usize = 0x2058;
    pub const PITCH: usize = 0x205c;
    pub const NODE: usize = 0x2094;
    pub const MATRIX: usize = 0x2098;
}

mod slot_at {
    pub const FLAGS: usize = 0;
    pub const STATE: usize = 4;
    pub const MANAGER: usize = 8;
    pub const TIMER: usize = 0x6c;
    pub const CLIP: usize = 0x84;
    pub const WANTED: usize = 0xa0;
    pub const SCALE: usize = 0xb0;
    pub const PHASE: usize = 0xd4;
    pub const TRACKS: [usize; 3] = [0xd8, 0xdc, 0xe0];
    pub const POSITION: usize = 0xe4;
    pub const VELOCITY: usize = 0xe8;
    pub const IDLE: usize = 0xec;
    pub const IDLE_LIMIT: usize = 0xee;
    pub const END: usize = 0xf0;
    pub const COOLDOWN: usize = 0xf2;
    pub const NODE: usize = 0x2fc;
    pub const FLAGGED: usize = 0x2fe;
    pub const NODES: usize = 0x300;
    pub const NODES_AFTER: usize = 0x304;
}

fn get_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn get_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn set_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn set_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn get_timer(bytes: &[u8], at: usize) -> PoseBlend {
    // The timer reads as stopped when its duration is zero, whatever else
    // the bytes hold (`players_phases::blend::read`).
    let duration = bytes[at + 1] as i8;
    if duration == 0 {
        return PoseBlend::default();
    }
    PoseBlend {
        elapsed: bytes[at] as i8,
        duration,
        flags: bytes[at + 3],
    }
}

fn set_timer(bytes: &mut [u8], at: usize, timer: PoseBlend) {
    bytes[at + 1] = timer.duration as u8;
    bytes[at] = timer.elapsed as u8;
    bytes[at + 3] = timer.flags;
}

/// One user's first-person block.
#[derive(Clone, Eq, PartialEq)]
pub struct Block {
    bytes: Box<[u8; BLOCK_SIZE]>,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            bytes: Box::new([0; BLOCK_SIZE]),
        }
    }
}

impl std::fmt::Debug for Block {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Block")
            .field("flags", &self.flags())
            .field("unit", &self.unit())
            .field("selection", &self.selection())
            .finish_non_exhaustive()
    }
}

impl Block {
    /// A block from its `0x20cc` guest bytes; `None` for another length.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut block = Self::default();
        if bytes.len() != BLOCK_SIZE {
            return None;
        }
        block.bytes.copy_from_slice(bytes);
        Some(block)
    }

    /// The block's guest bytes.
    pub fn as_bytes(&self) -> &[u8; BLOCK_SIZE] {
        &self.bytes
    }

    pub fn flags(&self) -> u32 {
        get_u32(&self.bytes[..], at::FLAGS)
    }

    pub fn set_flags(&mut self, flags: u32) {
        set_u32(&mut self.bytes[..], at::FLAGS, flags);
    }

    pub fn has(&self, mask: u32) -> bool {
        self.flags() & mask != 0
    }

    pub fn set(&mut self, mask: u32, on: bool) {
        let flags = self.flags();
        self.set_flags(if on { flags | mask } else { flags & !mask });
    }

    /// The unit handle the view is built from, [`NONE`] for none.
    pub fn unit(&self) -> u32 {
        get_u32(&self.bytes[..], at::UNIT)
    }

    pub fn set_unit(&mut self, unit: u32) {
        set_u32(&mut self.bytes[..], at::UNIT, unit);
    }

    /// The model selection the block was last built for.
    pub fn selection(&self) -> u32 {
        get_u32(&self.bytes[..], at::SELECTION)
    }

    pub fn set_selection(&mut self, selection: u32) {
        set_u32(&mut self.bytes[..], at::SELECTION, selection);
    }

    /// The block timer `+0x202c`.
    pub fn timer(&self) -> PoseBlend {
        get_timer(&self.bytes[..], at::TIMER)
    }

    pub fn set_timer(&mut self, timer: PoseBlend) {
        set_timer(&mut self.bytes[..], at::TIMER, timer);
    }

    /// Whether the block timer's byte `+0x202d` (its duration) is set.
    pub fn timer_set(&self) -> bool {
        self.bytes[at::TIMER + 1] != 0
    }

    fn float(&self, at: usize) -> u32 {
        get_u32(&self.bytes[..], at)
    }

    fn set_float(&mut self, at: usize, bits: u32) {
        set_u32(&mut self.bytes[..], at, bits);
    }

    /// The axis filter's two outputs, as binary32 bit patterns.
    pub fn filter(&self) -> [u32; 2] {
        at::FILTER.map(|at| self.float(at))
    }

    pub fn set_filter(&mut self, value: [u32; 2]) {
        for (at, bits) in at::FILTER.into_iter().zip(value) {
            self.set_float(at, bits);
        }
    }

    /// The rolled axes, as binary32 bit patterns.
    pub fn rolled(&self) -> [u32; 2] {
        at::ROLLED.map(|at| self.float(at))
    }

    pub fn set_rolled(&mut self, value: [u32; 2]) {
        for (at, bits) in at::ROLLED.into_iter().zip(value) {
            self.set_float(at, bits);
        }
    }

    pub fn inputs(&self) -> u32 {
        self.float(at::INPUTS)
    }

    pub fn set_inputs(&mut self, bits: u32) {
        self.set_float(at::INPUTS, bits);
    }

    pub fn roll(&self) -> u32 {
        self.float(at::ROLL)
    }

    pub fn set_roll(&mut self, bits: u32) {
        self.set_float(at::ROLL, bits);
    }

    pub fn pitch(&self) -> u32 {
        self.float(at::PITCH)
    }

    pub fn set_pitch(&mut self, bits: u32) {
        self.set_float(at::PITCH, bits);
    }

    /// The unit's node word `+0x2094`.
    pub fn node(&self) -> u32 {
        get_u32(&self.bytes[..], at::NODE)
    }

    pub fn set_node(&mut self, node: u32) {
        set_u32(&mut self.bytes[..], at::NODE, node);
    }

    /// The 13-word matrix at `+0x2098`.
    pub fn matrix(&self) -> [u32; 13] {
        std::array::from_fn(|i| get_u32(&self.bytes[..], at::MATRIX + 4 * i))
    }

    /// Words 0, 1, 5 and 9 to `one` (`1.0`'s bits), the rest to zero.
    pub fn set_identity(&mut self, one: u32) {
        for i in 0..13 {
            let word = if [0, 1, 5, 9].contains(&i) { one } else { 0 };
            set_u32(&mut self.bytes[..], at::MATRIX + 4 * i, word);
        }
    }

    pub fn slot(&self, slot: usize) -> Slot<'_> {
        assert!(slot < SLOTS, "a block has {SLOTS} slots");
        let start = SLOT_BASE + SLOT_SIZE * slot;
        Slot(&self.bytes[start..start + SLOT_SIZE])
    }

    pub fn slot_mut(&mut self, slot: usize) -> SlotMut<'_> {
        assert!(slot < SLOTS, "a block has {SLOTS} slots");
        let start = SLOT_BASE + SLOT_SIZE * slot;
        SlotMut(&mut self.bytes[start..start + SLOT_SIZE])
    }

    /// Whether the phase has to rebuild the block for `unit` and
    /// `selection` (`0x165dc1` step 3).
    pub fn needs_bind(&self, unit: u32, selection: u32) -> bool {
        self.unit() != unit || self.selection() != selection
    }

    /// `0x1682bf`, the data half: a block that holds another unit has the
    /// on bit of each slot cleared (`0x168311(slot, 0)`), its own on bit
    /// cleared, and the unit and selection stored. A block that already
    /// holds the unit is left alone, even when the selection differs.
    /// Returns whether the slots have to be refreshed.
    pub fn bind(&mut self, unit: u32, selection: u32) -> bool {
        if self.unit() == unit {
            return false;
        }
        for slot in 0..SLOTS {
            self.slot_mut(slot).set_on(false);
        }
        self.set(flag::ON, false);
        self.set_unit(unit);
        self.set_selection(selection);
        true
    }

    /// `0x167e86` step 1, the data half: the slot's on bit cleared, its
    /// state to none (the state events are the caller's), the block's
    /// blend and node bits off, the matrix to identity, the slot's node
    /// count 0 and its transform and node bits off.
    pub fn reset_slot(&mut self, slot: usize, one: u32) {
        self.slot_mut(slot).set_on(false);
        self.slot_mut(slot).set_state(NONE);
        self.set(flag::BLEND, false);
        self.set_identity(one);
        self.set(flag::NODE, false);
        let mut s = self.slot_mut(slot);
        s.set_nodes_after(0);
        s.clear_flags(slot_flag::TRANSFORM | slot_flag::NODE);
    }
}

/// A slot, read.
#[derive(Clone, Copy)]
pub struct Slot<'a>(&'a [u8]);

/// A slot, written.
pub struct SlotMut<'a>(&'a mut [u8]);

impl Slot<'_> {
    pub fn flags(&self) -> u32 {
        get_u32(self.0, slot_at::FLAGS)
    }

    pub fn on(&self) -> bool {
        self.flags() & slot_flag::ON != 0
    }

    /// The weapon id the slot is built for, [`NONE`] for none.
    pub fn state(&self) -> u32 {
        get_u32(self.0, slot_at::STATE)
    }

    /// The offset of the animation manager in the slot.
    pub const MANAGER: usize = slot_at::MANAGER;

    pub fn timer(&self) -> PoseBlend {
        get_timer(self.0, slot_at::TIMER)
    }

    pub fn clip(&self) -> u32 {
        get_u32(self.0, slot_at::CLIP)
    }

    pub fn wanted(&self) -> u32 {
        get_u32(self.0, slot_at::WANTED)
    }

    pub fn scale(&self) -> u32 {
        get_u32(self.0, slot_at::SCALE)
    }

    pub fn phase(&self) -> u32 {
        get_u32(self.0, slot_at::PHASE)
    }

    pub fn tracks(&self) -> [u32; 3] {
        slot_at::TRACKS.map(|at| get_u32(self.0, at))
    }

    pub fn position(&self) -> u32 {
        get_u32(self.0, slot_at::POSITION)
    }

    pub fn velocity(&self) -> u32 {
        get_u32(self.0, slot_at::VELOCITY)
    }

    pub fn idle(&self) -> u16 {
        get_u16(self.0, slot_at::IDLE)
    }

    pub fn idle_limit(&self) -> u16 {
        get_u16(self.0, slot_at::IDLE_LIMIT)
    }

    pub fn end(&self) -> u16 {
        get_u16(self.0, slot_at::END)
    }

    pub fn cooldown(&self) -> u16 {
        get_u16(self.0, slot_at::COOLDOWN)
    }

    pub fn node(&self) -> u16 {
        get_u16(self.0, slot_at::NODE)
    }

    pub fn flagged(&self) -> u16 {
        get_u16(self.0, slot_at::FLAGGED)
    }

    pub fn nodes(&self) -> u32 {
        get_u32(self.0, slot_at::NODES)
    }

    pub fn nodes_after(&self) -> u32 {
        get_u32(self.0, slot_at::NODES_AFTER)
    }
}

impl SlotMut<'_> {
    pub fn view(&self) -> Slot<'_> {
        Slot(&*self.0)
    }

    pub fn set_flags(&mut self, flags: u32) {
        set_u32(self.0, slot_at::FLAGS, flags);
    }

    pub fn clear_flags(&mut self, mask: u32) {
        let flags = self.view().flags();
        self.set_flags(flags & !mask);
    }

    pub fn set_flag(&mut self, mask: u32) {
        let flags = self.view().flags();
        self.set_flags(flags | mask);
    }

    /// `0x168311(user, slot, on)`: the on bit to `on`, the word untouched
    /// when it already is.
    pub fn set_on(&mut self, on: bool) {
        if self.view().on() == on {
            return;
        }
        if on {
            self.set_flag(slot_flag::ON);
        } else {
            self.clear_flags(slot_flag::ON);
        }
    }

    pub fn set_state(&mut self, state: u32) {
        set_u32(self.0, slot_at::STATE, state);
    }

    pub fn set_timer(&mut self, timer: PoseBlend) {
        set_timer(self.0, slot_at::TIMER, timer);
    }

    pub fn set_clip(&mut self, clip: u32) {
        set_u32(self.0, slot_at::CLIP, clip);
    }

    pub fn set_wanted(&mut self, clip: u32) {
        set_u32(self.0, slot_at::WANTED, clip);
    }

    pub fn set_scale(&mut self, bits: u32) {
        set_u32(self.0, slot_at::SCALE, bits);
    }

    pub fn set_phase(&mut self, bits: u32) {
        set_u32(self.0, slot_at::PHASE, bits);
    }

    pub fn set_tracks(&mut self, tracks: [u32; 3]) {
        for (at, track) in slot_at::TRACKS.into_iter().zip(tracks) {
            set_u32(self.0, at, track);
        }
    }

    pub fn set_position(&mut self, bits: u32) {
        set_u32(self.0, slot_at::POSITION, bits);
    }

    pub fn set_velocity(&mut self, bits: u32) {
        set_u32(self.0, slot_at::VELOCITY, bits);
    }

    pub fn set_idle(&mut self, value: u16) {
        set_u16(self.0, slot_at::IDLE, value);
    }

    pub fn set_idle_limit(&mut self, value: u16) {
        set_u16(self.0, slot_at::IDLE_LIMIT, value);
    }

    pub fn set_end(&mut self, value: u16) {
        set_u16(self.0, slot_at::END, value);
    }

    pub fn set_cooldown(&mut self, value: u16) {
        set_u16(self.0, slot_at::COOLDOWN, value);
    }

    pub fn set_node(&mut self, value: u16) {
        set_u16(self.0, slot_at::NODE, value);
    }

    pub fn set_flagged(&mut self, value: u16) {
        set_u16(self.0, slot_at::FLAGGED, value);
    }

    pub fn set_nodes(&mut self, value: u32) {
        set_u32(self.0, slot_at::NODES, value);
    }

    pub fn set_nodes_after(&mut self, value: u32) {
        set_u32(self.0, slot_at::NODES_AFTER, value);
    }
}

/// The four users' blocks.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FirstPersonStore {
    pub users: [Block; USERS],
}

impl FirstPersonStore {
    /// The store from the guest's blocks, `USERS * BLOCK_SIZE` bytes from
    /// `[0x4e9bc8]`; `None` for another length.
    pub fn import(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != USERS * BLOCK_SIZE {
            return None;
        }
        let mut store = Self::default();
        for (user, block) in store.users.iter_mut().enumerate() {
            *block = Block::from_bytes(&bytes[user * BLOCK_SIZE..(user + 1) * BLOCK_SIZE])?;
        }
        Some(store)
    }

    /// The guest's blocks back, the inverse of [`Self::import`].
    pub fn export(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(USERS * BLOCK_SIZE);
        for block in &self.users {
            bytes.extend_from_slice(block.as_bytes());
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: u32 = 0x3f80_0000;

    fn word(block: &Block, at: usize) -> u32 {
        get_u32(&block.as_bytes()[..], at)
    }

    #[test]
    fn the_layout_is_retails() {
        assert_eq!(BLOCK_SIZE, 0x20cc);
        assert!(SLOT_BASE + SLOTS * SLOT_SIZE <= at::TIMER);
        let mut block = Block::default();
        block.set_unit(0xe0e0_0001);
        block.set_selection(3);
        block.set_flags(5);
        assert_eq!(word(&block, 4), 0xe0e0_0001);
        assert_eq!(word(&block, 8), 3);
        assert_eq!(word(&block, 0), 5);
        block.slot_mut(1).set_state(0x44);
        assert_eq!(word(&block, 0xc + 0x1010 + 4), 0x44);
        block.slot_mut(0).set_nodes(9);
        assert_eq!(word(&block, 0xc + 0x300), 9);
        block.set_roll(ONE);
        block.set_pitch(2);
        assert_eq!((word(&block, 0x2058), word(&block, 0x205c)), (ONE, 2));
    }

    #[test]
    fn a_timer_is_elapsed_duration_and_flags() {
        let mut block = Block::default();
        let timer = PoseBlend { elapsed: -3, duration: 9, flags: 3 };
        block.slot_mut(1).set_timer(timer);
        assert_eq!(block.slot(1).timer(), timer);
        let base = 0xc + 0x1010 + 0x6c;
        assert_eq!(&block.as_bytes()[base..base + 4], &[0xfd, 9, 0, 3]);
        // A zero duration is a stopped timer, whatever else is stored.
        block.slot_mut(1).set_timer(PoseBlend { elapsed: 4, duration: 0, flags: 1 });
        assert_eq!(block.slot(1).timer(), PoseBlend::default());
        block.set_timer(PoseBlend { elapsed: 1, duration: 2, flags: 1 });
        assert!(block.timer_set());
        assert_eq!(block.as_bytes()[0x202d], 2);
    }

    #[test]
    fn binding_a_new_unit_turns_the_slots_off() {
        let mut block = Block::default();
        block.set_unit(NONE);
        block.set(flag::ON, true);
        block.slot_mut(0).set_on(true);
        block.slot_mut(1).set_on(true);
        block.slot_mut(1).set_flag(slot_flag::TRANSFORM);
        assert!(block.needs_bind(7, 2));
        assert!(block.bind(7, 2));
        assert_eq!((block.unit(), block.selection()), (7, 2));
        assert!(!block.has(flag::ON));
        assert!(!block.slot(0).on());
        assert!(!block.slot(1).on());
        assert_eq!(block.slot(1).flags(), slot_flag::TRANSFORM, "only the on bit");
        assert!(!block.needs_bind(7, 2));
    }

    #[test]
    fn binding_the_held_unit_leaves_the_selection() {
        let mut block = Block::default();
        block.set_unit(7);
        block.set_selection(1);
        block.set(flag::ON, true);
        assert!(block.needs_bind(7, 2));
        assert!(!block.bind(7, 2));
        assert_eq!(block.selection(), 1);
        assert!(block.has(flag::ON));
    }

    #[test]
    fn a_slot_reset_matches_the_refresh_prologue() {
        let mut block = Block::default();
        block.set_flags(flag::ON | flag::BLEND | flag::NODE);
        block.set_node(0x1234);
        block.slot_mut(0).set_flags(7);
        block.slot_mut(0).set_state(0x40);
        block.slot_mut(0).set_nodes(5);
        block.slot_mut(0).set_nodes_after(6);
        block.reset_slot(0, ONE);
        assert_eq!(block.flags(), flag::ON, "bits 1 and 2 off");
        assert_eq!(block.slot(0).flags(), 0, "on, transform and node off");
        assert_eq!(block.slot(0).state(), NONE);
        assert_eq!(block.slot(0).nodes(), 5, "the node count word is `+0x300`, left alone");
        assert_eq!(block.slot(0).nodes_after(), 0);
        let mut identity = [0u32; 13];
        for i in [0, 1, 5, 9] {
            identity[i] = ONE;
        }
        assert_eq!(block.matrix(), identity);
        assert_eq!(block.node(), 0x1234, "the node is the slot refresh's");
    }

    #[test]
    fn a_store_round_trips_the_guest_bytes() {
        let bytes: Vec<u8> = (0..USERS * BLOCK_SIZE).map(|i| (i * 31 % 251) as u8).collect();
        let store = FirstPersonStore::import(&bytes).unwrap();
        assert_eq!(store.export(), bytes);
        assert_eq!(store.users[2].unit(), get_u32(&bytes, 2 * BLOCK_SIZE + 4));
        assert!(FirstPersonStore::import(&bytes[1..]).is_none());
        assert!(Block::from_bytes(&bytes[..BLOCK_SIZE - 1]).is_none());
    }

    #[test]
    fn a_set_on_that_changes_nothing_leaves_the_word() {
        let mut block = Block::default();
        block.slot_mut(0).set_flags(0xffff_fffe);
        block.slot_mut(0).set_on(false);
        assert_eq!(block.slot(0).flags(), 0xffff_fffe);
        block.slot_mut(0).set_on(true);
        assert_eq!(block.slot(0).flags(), 0xffff_ffff);
    }
}
