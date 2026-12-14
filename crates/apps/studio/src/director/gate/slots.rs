//! The kit's sixteen squad slots: which ones the director filled.

use std::collections::{BTreeMap, BTreeSet};

/// The kit's slots, `0..SLOTS`.
pub const SLOTS: u8 = 16;

/// Ticks a placed squad may take to show an actor before it counts gone.
const GRACE_TICKS: u64 = 90;

#[derive(Clone, Debug, PartialEq)]
pub struct Mine {
    pub class: String,
    pub zone: u8,
    pub placed_tick: u64,
    /// False once its slot has shown no live actor past the grace.
    pub alive: bool,
}

/// The director takes the highest free slot and remembers it as its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots {
    mine: BTreeMap<u8, Mine>,
    /// Slots with a live actor of their scenario squad (`world.ai`), whoever
    /// placed it.
    live: BTreeSet<u8>,
    now: u64,
    /// The team's lives pool, for `give_lives`.
    lives: u16,
}

impl Slots {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one sample: `live` the slots with a live actor, `tick` the
    /// sample's tick, `lives` the team's pool.
    pub fn refresh(&mut self, live: &[u8], tick: u64, lives: u16) {
        self.live = live.iter().copied().collect();
        self.now = tick;
        self.lives = lives;
        for (slot, m) in self.mine.iter_mut() {
            m.alive = self.live.contains(slot) || tick.saturating_sub(m.placed_tick) <= GRACE_TICKS;
        }
    }

    pub fn lives(&self) -> u16 {
        self.lives
    }

    pub fn is_free(&self, slot: u8) -> bool {
        slot < SLOTS && !self.live.contains(&slot) && !self.mine.get(&slot).is_some_and(|m| m.alive)
    }

    pub fn free_count(&self) -> usize {
        (0..SLOTS).filter(|s| self.is_free(*s)).count()
    }

    /// The highest free slot.
    pub fn highest_free(&self) -> Option<u8> {
        (0..SLOTS).rev().find(|s| self.is_free(*s))
    }

    /// Take the highest free slot for a squad.
    pub fn take(&mut self, class: &str, zone: u8) -> Option<u8> {
        let slot = self.highest_free()?;
        self.mine.insert(
            slot,
            Mine {
                class: class.to_owned(),
                zone,
                placed_tick: self.now,
                alive: true,
            },
        );
        Some(slot)
    }

    /// Give a slot back (its placement was not sent).
    pub fn release(&mut self, slot: u8) {
        self.mine.remove(&slot);
    }

    /// The squad the director filled in `slot`, live or gone.
    pub fn mine(&self, slot: u8) -> Option<&Mine> {
        self.mine.get(&slot)
    }
}
