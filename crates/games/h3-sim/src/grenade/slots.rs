//! The four grenade slots' rules as plain functions over a unit's
//! [`Slots`] and the match's grenade [`Table`]
//! (docs/rewrites/h3-weapons.md, "Grenade slots"). Marks: E is read from
//! the XEX (docs/rewrites/notes/2026-12-06-h3-weapons-research.md,
//! "The unit's grenade state"); D is this port's rule where the XEX's select,
//! decrement and release were not located (slice 1), built from the retail
//! data and Halo 2's walk (`cbec0`).
//!
//! | Rule | Mark |
//! |---|---|
//! | counts are signed bytes, slot `n` at unit `+0x28c + n`; the selected byte is `+0x28a`, the wanted `+0x28b` | E |
//! | a pickup fills the slot whose `matg` equipment names the item; refused at the slot's maximum; sets the unit flag | E |
//! | a death drops one item per count, in slot order, each count falling to 0 | E |
//! | creation sets `count[bipd type]` from the biped; a loadout load copies the four counts, clamped to each slot's maximum, and selects the first slot with a count when nothing is wanted | E |
//! | a throw asks animation mode `0x22` (`0x70` with two weapons) and falls back to state `0x8a` for weapon modes 0 and 7 | E |
//! | the cycle is `cbec0`'s walk over four slots, skipping a slot with no count or no filled `matg` element | D |
//! | a pickup into an empty selection selects its slot | D |
//! | the count falls at the release, not the start; a throw that never releases costs nothing | D |
//! | an emptied slot moves the selection to the next slot with a count, and stays when none has | D |

use sim_objects::grenade_steps::{
    Dropped, Loadout, MODE_THROW, MODE_THROW_DUAL, Refused, Release, SLOTS, STATE_THROW_FALLBACK, Slots, ThrowCtx,
    ThrowStart,
};
use sim_tags::grenade::Grenades;

/// The answer of `cbec0` for no slot.
pub const NO_SLOT: u16 = 0xffff;

/// A tag reference that names nothing.
pub const NONE: u32 = 0xffff_ffff;

/// The match's grenade table as the rules read it: per slot the carried
/// maximum and the tags the slot names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    pub max: [i16; SLOTS],
    pub effect: [u32; SLOTS],
    pub equipment: [u32; SLOTS],
    pub projectile: [u32; SLOTS],
}

impl Table {
    /// A table with no slot filled.
    pub const EMPTY: Table = Table { max: [0; SLOTS], effect: [NONE; SLOTS], equipment: [NONE; SLOTS], projectile: [NONE; SLOTS] };

    /// The table of the globals' `h3_grenades` block; a slot the block does
    /// not list is empty.
    pub fn of(g: &Grenades) -> Table {
        let mut t = Table::EMPTY;
        for i in 0..SLOTS {
            if let Some(s) = g.slot(i) {
                t.max[i] = s.maximum_count;
                t.effect[i] = s.throwing_effect.datum;
                t.equipment[i] = s.equipment.datum;
                t.projectile[i] = s.projectile.datum;
            }
        }
        t
    }

    /// Whether the slot's element is filled: it carries some and names a
    /// projectile to throw.
    pub fn filled(&self, slot: usize) -> bool {
        slot < SLOTS && self.max[slot] > 0 && self.projectile[slot] != NONE
    }
}

/// A slot that can be thrown now: filled, and with a count.
fn usable(slots: &Slots, table: &Table, slot: usize) -> bool {
    slots.counts[slot] > 0 && table.filled(slot)
}

/// The slot after `slot` walking up (`third` of 0 or more) or down.
fn step(slot: usize, third: i16) -> usize {
    if third >= 0 { (slot + 1) % SLOTS } else { (slot + SLOTS - 1) % SLOTS }
}

/// `cbec0(unit, want, third)` over four slots: the slot to take, [`NO_SLOT`]
/// for none. The walk starts at `want` (`-1` is 0) and takes the first slot
/// that is usable: `want` itself when `third` is zero, or any other; for a
/// non-zero `third` `want` is passed over unless it is the only one. It
/// stops where it began and answers the last slot taken. A `want` outside
/// `-1..4` answers none.
pub fn pick(slots: &Slots, table: &Table, want: i16, third: i16) -> u16 {
    let first = if want == -1 { 0 } else { want };
    let Ok(first) = usize::try_from(first) else {
        return NO_SLOT;
    };
    if first >= SLOTS {
        return NO_SLOT;
    }
    let (mut slot, mut taken) = (first, NO_SLOT);
    loop {
        if usable(slots, table, slot) {
            taken = slot as u16;
            if slot != first || third == 0 {
                return taken;
            }
        }
        slot = step(slot, third);
        if slot == first {
            return taken;
        }
    }
}

/// The unit touches the item whose definition is `item`: the slot whose
/// equipment it is and the slots after, `None` when no slot names it or the
/// slot is at its maximum. A unit with nothing selected selects the slot (D).
pub fn pickup(slots: &Slots, table: &Table, item: u32) -> Option<(u8, Slots)> {
    if item == NONE {
        return None;
    }
    let slot = (0..SLOTS).find(|&i| table.equipment[i] == item)?;
    if i16::from(slots.counts[slot]) >= table.max[slot] {
        return None;
    }
    let mut next = *slots;
    next.counts[slot] += 1;
    if next.selected == -1 {
        next.selected = slot as i8;
        next.wanted = slot as i8;
    }
    Some((slot as u8, next))
}

/// The throw input: the animation mode to ask for. Nothing is spent yet.
pub fn start(slots: &Slots, table: &Table, ctx: ThrowCtx) -> Result<ThrowStart, Refused> {
    let slot = usize::try_from(slots.selected).ok().filter(|&s| s < SLOTS).ok_or(Refused::NoGrenade)?;
    if !table.filled(slot) || (slots.counts[slot] <= 0 && !ctx.unlimited) {
        return Err(Refused::NoGrenade);
    }
    if ctx.prevents {
        return Err(Refused::Weapon);
    }
    Ok(ThrowStart {
        slot: slot as u8,
        mode: if ctx.dual { MODE_THROW_DUAL } else { MODE_THROW },
        fallback: matches!(ctx.weapon_mode, 0 | 7).then_some((MODE_THROW, STATE_THROW_FALLBACK)),
    })
}

/// The release of a throw of `slot`: the count falls (unless the match's
/// grenades are unlimited) and the slot's effect and projectile are named.
/// `None` when the slot is not filled or has none left. An emptied selected
/// slot moves the selection to the next slot with a count (D).
pub fn release(slots: &Slots, table: &Table, slot: usize, unlimited: bool) -> Option<Release> {
    if !table.filled(slot) || (slots.counts[slot] <= 0 && !unlimited) {
        return None;
    }
    let mut next = *slots;
    if !unlimited {
        next.counts[slot] -= 1;
    }
    if next.selected == slot as i8 && next.counts[slot] == 0 {
        let to = pick(&next, table, slot as i16, 1);
        if to != NO_SLOT {
            next.selected = to as i8;
            next.wanted = to as i8;
        }
    }
    Some(Release { slot: slot as u8, effect: table.effect[slot], projectile: table.projectile[slot], slots: next })
}

/// A death: one item per count, slot by slot, each count falling to 0. A
/// slot whose element names no equipment drops nothing but still empties.
/// The unit is left with nothing selected.
pub fn drops(slots: &Slots, table: &Table) -> (Vec<Dropped>, Slots) {
    let mut out = Vec::new();
    let mut next = *slots;
    for slot in 0..SLOTS {
        while next.counts[slot] > 0 {
            if table.equipment[slot] != NONE {
                out.push(Dropped { slot: slot as u8, equipment: table.equipment[slot] });
            }
            next.counts[slot] -= 1;
        }
    }
    next.selected = -1;
    next.wanted = -1;
    (out, next)
}

/// A count clamped to `0..=max` (and to a signed byte).
fn clamped(count: i16, max: i16) -> i8 {
    count.clamp(0, max.clamp(0, 127)) as i8
}

/// Creation and loadout: the biped's type and count fill their slot, the
/// variant's four counts (when it has them) replace the counts, each clamped
/// to the slot's maximum (`min(variant, definition)`); with nothing wanted
/// the first slot with a count is selected and wanted.
pub fn loadout(slots: &Slots, table: &Table, load: Loadout) -> Slots {
    let mut next = *slots;
    if let Ok(kind) = usize::try_from(load.kind) {
        if kind < SLOTS {
            next.counts[kind] = clamped(load.count, table.max[kind]);
        }
    }
    if let Some(variant) = load.variant {
        for (i, v) in variant.iter().enumerate() {
            next.counts[i] = clamped(i16::from(*v), table.max[i]);
        }
    }
    if next.wanted == -1 {
        if let Some(first) = (0..SLOTS).find(|&i| next.counts[i] > 0) {
            next.selected = first as i8;
            next.wanted = first as i8;
        }
    }
    next
}
