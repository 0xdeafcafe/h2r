//! Each co-op player a hero or a Sangheili armour
//! (docs/live/coop/live-coop-clankers.md, "Characters: the roster").
//!
//! The map globals' player representation block (`matg+0x138`, elements
//! of `0xbc`, the unit tagref at `+0xb0`) holds one filled element on a
//! campaign level (the Chief's on his levels, the Arbiter's on the
//! Arbiter's) and two free ones everywhere. The player's model byte
//! (player `+0x88`, as the rules' `set_body` writes it) indexes it, and
//! in a campaign the index is the element: a spawn whose byte is 2
//! reads element 2.
//!
//! For a player of seat 1 or more whose roster body is not the level's
//! own hero, the feature writes that body's unit datum into element 2
//! (with the hero element's first-person hands and body, so a human on
//! the body keeps a view) and the player's byte to 2, before
//! `PLAYER_SPAWN` runs, and puts both back after it
//! ([`put`], [`restore`]). Every console makes the same writes on the
//! same tick, as `coop-players` does. The retail table is keyed by the
//! level's own hero unit datum (stable on every disc, and naming no
//! tag names, which the loaded game's index does not carry); a level the
//! table does not know keeps the stock bodies.

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use guest_layout::memory::MemFault;
use guest_layout::points;
use hooks::Flow;

use crate::coop_players::{Player, is_campaign, players};
use crate::coop_probe::Arm;

pub const FEATURE: &str = "coop-roster";

/// The globals' player representation block (h1_convert `globals.rs`).
pub const REPRESENTATION: u32 = 0x138;
/// One element of it.
pub const REPRESENTATION_SIZE: u32 = 0xbc;
/// The element's unit tagref: the group at `+0`, the datum at `+4`.
pub const UNIT: u32 = 0xb0;
/// The element's first-person hands tagref.
pub const HANDS: u32 = 0x0;
/// The element's first-person body tagref.
pub const FP_BODY: u32 = 0x8;
/// The element every spawn may write: empty on every campaign map.
pub const SCRATCH: u32 = 2;
/// The player's model byte in a player datum (the rules' `set_body`
/// writes the same one, `rules/world/body.rs`).
pub const MODEL: u32 = 0x88;

/// One retail campaign level's roster bipeds, by datum: the census
/// (docs/live/coop/notes/2026-12-02-coop-roster-census.md) read them
/// off the disc, where they are stable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Roster {
    pub chief: u32,
    pub dervish: Option<u32>,
    pub elite: u32,
    pub ranger: Option<u32>,
    pub heretic: Option<u32>,
}

/// The retail levels, keyed by their own hero's unit datum (element 0's
/// on a Chief level, element 1's on an Arbiter's).
pub static RETAIL: &[(u32, Roster)] = &[
    // 00a_introduction
    (
        0xe77f_060a,
        Roster {
            chief: 0xe77f_060a,
            dervish: None,
            elite: 0xe578_0403,
            ranger: None,
            heretic: None,
        },
    ),
    // 01a_tutorial: the Chief alone; every seat past the hero is his
    // own body again.
    (
        0xeae1_096c,
        Roster {
            chief: 0xeae1_096c,
            dervish: None,
            elite: 0,
            ranger: None,
            heretic: None,
        },
    ),
    // 01b_spacestation
    (
        0xfb66_192e,
        Roster {
            chief: 0xfb66_192e,
            dervish: Some(0xfcc2_1a8a),
            elite: 0xe37e_0209,
            ranger: Some(0xf390_1158),
            heretic: None,
        },
    ),
    // 03a_oldmombasa
    (
        0xf40a_1293,
        Roster {
            chief: 0xf40a_1293,
            dervish: None,
            elite: 0xf0d8_0f62,
            ranger: None,
            heretic: None,
        },
    ),
    // 03b_newmombasa
    (
        0xf513_139c,
        Roster {
            chief: 0xf513_139c,
            dervish: None,
            elite: 0xf1e2_106c,
            ranger: None,
            heretic: None,
        },
    ),
    // 04a_gasgiant (an Arbiter level)
    (
        0xedd6_0b89,
        Roster {
            chief: 0xf675_142b,
            dervish: Some(0xedd6_0b89),
            elite: 0xea8e_0918,
            ranger: None,
            heretic: Some(0xe754_05df),
        },
    ),
    // 04b_floodlab (an Arbiter level)
    (
        0xed12_0b9b,
        Roster {
            chief: 0xf6b1_1466,
            dervish: Some(0xed12_0b9b),
            elite: 0xec0c_0a95,
            ranger: None,
            heretic: Some(0xe966_07f0),
        },
    ),
    // 05a_deltaapproach
    (
        0xf187_1011,
        Roster {
            chief: 0xf187_1011,
            dervish: None,
            elite: 0xfb2f_180c,
            ranger: Some(0xff83_1d3a),
            heretic: None,
        },
    ),
    // 05b_deltatowers
    (
        0xef05_0d8f,
        Roster {
            chief: 0xef05_0d8f,
            dervish: None,
            elite: 0xeb4a_09d5,
            ranger: Some(0xfe25_1b56),
            heretic: None,
        },
    ),
    // 06a_sentinelwalls (an Arbiter level)
    (
        0xe478_0303,
        Roster {
            chief: 0xfec5_1c79,
            dervish: Some(0xe478_0303),
            elite: 0xeaf3_097e,
            ranger: None,
            heretic: None,
        },
    ),
    // 06b_floodzone (an Arbiter level)
    (
        0xedf5_0c7f,
        Roster {
            chief: 0xfd00_1b71,
            dervish: Some(0xedf5_0c7f),
            elite: 0xefeb_0e75,
            ranger: None,
            heretic: None,
        },
    ),
    // 07a_highcharity
    (
        0xeed3_0d18,
        Roster {
            chief: 0xeed3_0d18,
            dervish: Some(0xf4b7_12fb),
            elite: 0xf55d_13a1,
            ranger: Some(0xfb50_197e),
            heretic: None,
        },
    ),
    // 07b_forerunnership
    (
        0xef73_0d40,
        Roster {
            chief: 0xef73_0d40,
            dervish: None,
            elite: 0xf0eb_0eb8,
            ranger: None,
            heretic: None,
        },
    ),
    // 08a_deltacliffs (an Arbiter level)
    (
        0xf2be_108b,
        Roster {
            chief: 0xf229_0ff6,
            dervish: Some(0xf2be_108b),
            elite: 0xebee_09a2,
            ranger: None,
            heretic: None,
        },
    ),
    // 08b_deltacontrol (an Arbiter level)
    (
        0xf2bb_1146,
        Roster {
            chief: 0xf6fc_1586,
            dervish: Some(0xf2bb_1146),
            elite: 0xf42c_12b7,
            ranger: None,
            heretic: None,
        },
    ),
];

/// The level's roster for a hero unit datum; `None` when the table does
/// not know the level, and the stock bodies stand.
pub fn roster_of(hero: u32) -> Option<&'static Roster> {
    RETAIL.iter().find(|(k, _)| *k == hero).map(|(_, r)| r)
}

/// What a game's roster provider says about one seat of its campaign.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeatLook {
    /// The unit datum the seat spawns in; `None` keeps the level's own
    /// hero body.
    pub body: Option<u32>,
    /// The primary armour colour index (an index of the globals' profile
    /// colour block, [`crate::appearance::palette`]) written to the
    /// player's look for the spawn; `None` keeps the player's own.
    pub primary: Option<u8>,
}

/// A game's roster for levels [`RETAIL`] does not know: Halo 1's levels
/// come through the Halo 2 engine as converted maps, and their roster is
/// the game crate's to say (docs/dev/multi-game.md). The engine names no
/// game: a game crate registers one with [`register_provider`].
pub trait RosterProvider: Send + Sync {
    /// The provider's name; one provider per name is kept.
    fn name(&self) -> &'static str;
    /// The seat's look on the loaded level whose own hero unit datum is
    /// `hero`; `None` when the level is not this game's.
    fn seat(&self, m: &dyn GuestMemory, seat: u16, hero: u32) -> Option<SeatLook>;
    /// The scenario starting profile (an index of the scenario's profile
    /// block) the seat's spawn applies on this level, spawn or respawn;
    /// `None` keeps the profile the spawn would take.
    fn profile(&self, _m: &dyn GuestMemory, _seat: u16, _hero: u32) -> Option<i16> {
        None
    }
}

/// The registered providers, asked in registration order.
#[derive(Default)]
pub struct Providers(Mutex<Vec<Arc<dyn RosterProvider>>>);

impl Providers {
    pub const fn new() -> Providers {
        Providers(Mutex::new(Vec::new()))
    }

    /// Adds `p`, unless one of its name is already here; true when added.
    pub fn register(&self, p: Arc<dyn RosterProvider>) -> bool {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if v.iter().any(|q| q.name() == p.name()) {
            return false;
        }
        v.push(p);
        true
    }

    /// The first provider's answer for the seat; `None` when none claims
    /// the level (the stock bodies stand).
    pub fn seat(&self, m: &dyn GuestMemory, seat: u16, hero: u32) -> Option<SeatLook> {
        let v = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        v.iter().find_map(|p| p.seat(m, seat, hero))
    }

    /// The first provider's starting profile for the seat.
    pub fn profile(&self, m: &dyn GuestMemory, seat: u16, hero: u32) -> Option<i16> {
        let v = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        v.iter().find_map(|p| p.profile(m, seat, hero))
    }
}

static PROVIDERS: Providers = Providers::new();

/// Registers a game's roster provider with the process's co-op roster.
pub fn register_provider(p: Arc<dyn RosterProvider>) -> bool {
    PROVIDERS.register(p)
}

impl Roster {
    /// The unit datum the player of `seat` spawns in; `None` keeps the
    /// stock body. Seat 0 is the level's own hero. Seat 1 is the other
    /// hero where the map carries the biped, else the first armour.
    /// The seats after the heroes cycle the armours the map carries
    /// (the Elite, the Ranger, the Heretic) around again, starting
    /// where the heroes stopped; a level with none (01a) falls back to
    /// the hero's own body.
    pub fn body(&self, seat: u16, hero: u32) -> Option<u32> {
        if seat == 0 {
            return None;
        }
        // Seat 1 the other hero where there is one; the armour cycle
        // starts there when there is not, one seat later when there is.
        let other = if hero == self.chief {
            self.dervish
        } else {
            Some(self.chief)
        };
        let first_armour = if other.is_some() { 2 } else { 1 };
        if seat == 1 && other.is_some() {
            return other;
        }
        let armours = [Some(self.elite), self.ranger, self.heretic]
            .into_iter()
            .flatten()
            .filter(|&d| d != 0)
            .collect::<Vec<_>>();
        if armours.is_empty() {
            return None;
        }
        Some(armours[usize::from(seat - first_armour) % armours.len()])
    }
}

/// The filled representation element of a campaign level: its index and
/// its hero's unit datum. `None` when the block does not read or holds
/// no body, and nobody's body should change.
pub fn hero_element(m: &dyn GuestMemory) -> Result<Option<(u32, u32)>, MemFault> {
    let g = m.u32(points::GAME_GLOBALS.base)?;
    let count = m.u32(g.wrapping_add(REPRESENTATION))?;
    let first = m.u32(g.wrapping_add(REPRESENTATION + 4))?;
    for e in 0..count.min(4) {
        let el = first.wrapping_add(e * REPRESENTATION_SIZE);
        let datum = m.u32(el.wrapping_add(UNIT + 4))?;
        if datum != 0 && datum != u32::MAX {
            return Ok(Some((e, datum)));
        }
    }
    Ok(None)
}

/// What [`put`] wrote, for [`restore`]: the model byte, and every word
/// of the scratch element it touched with the value that was there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swap {
    /// The player's model byte: its address and its own value.
    pub model: (u32, u8),
    /// The words written into element [`SCRATCH`], each as (address,
    /// the value that was there).
    pub wrote: [(u32, u32); 6],
}

/// Writes `body` in for the player at `player_at`'s spawn: element
/// [`SCRATCH`] takes the body's unit (the group word copied from the
/// hero's, whose species' biped it is), and the hero element's hands
/// and first-person body, so a local player on the body keeps a view
/// of its own species; the player's model byte goes to [`SCRATCH`].
/// `None` when the window is already open for this body
/// (`coop-players`' spawn re-enters `PLAYER_SPAWN`, and both passes
/// must see it).
pub fn put(
    m: &mut dyn GuestMemory,
    player_at: u32,
    body: u32,
    hero_el: u32,
) -> Result<Option<Swap>, MemFault> {
    let model_at = player_at.wrapping_add(MODEL);
    let was = m.u8(model_at)?;
    let g = m.u32(points::GAME_GLOBALS.base)?;
    let first = m.u32(g.wrapping_add(REPRESENTATION + 4))?;
    let from = first.wrapping_add(hero_el * REPRESENTATION_SIZE);
    let scratch = first.wrapping_add(SCRATCH * REPRESENTATION_SIZE);
    if was == SCRATCH as u8 && m.u32(scratch.wrapping_add(UNIT + 4))? == body {
        return Ok(None); // the window is already open
    }
    // The hands and body of the hero's species, the body's unit; every
    // word put back where it was by [`restore`]. The values are read
    // first: the writes are all through the one mutable borrow.
    let writes = [
        (
            scratch.wrapping_add(HANDS),
            m.u32(from.wrapping_add(HANDS))?,
        ),
        (
            scratch.wrapping_add(HANDS + 4),
            m.u32(from.wrapping_add(HANDS + 4))?,
        ),
        (
            scratch.wrapping_add(FP_BODY),
            m.u32(from.wrapping_add(FP_BODY))?,
        ),
        (
            scratch.wrapping_add(FP_BODY + 4),
            m.u32(from.wrapping_add(FP_BODY + 4))?,
        ),
        (scratch.wrapping_add(UNIT), m.u32(from.wrapping_add(UNIT))?),
        (scratch.wrapping_add(UNIT + 4), body),
    ];
    let mut wrote = [(0u32, 0u32); 6];
    for (i, (at, v)) in writes.iter().enumerate() {
        wrote[i] = (*at, m.u32(*at)?);
        m.set_u32(*at, *v)?;
    }
    m.set_u8(model_at, SCRATCH as u8)?;
    Ok(Some(Swap {
        model: (model_at, was),
        wrote,
    }))
}

/// Puts the player's own model byte and the scratch element back, word
/// for word.
pub fn restore(m: &mut dyn GuestMemory, s: Swap) -> Result<(), MemFault> {
    m.set_u8(s.model.0, s.model.1)?;
    for (at, was) in s.wrote {
        m.set_u32(at, was)?;
    }
    Ok(())
}

/// The body a spawn takes over for, when it takes one: the player's
/// address, the roster body and the hero element's index. None when the
/// game is not a campaign, the level is unknown, the seat's body is the
/// hero's own, or the player is not in the table.
pub fn spawn_body(m: &dyn GuestMemory, handle: u32) -> Result<Option<(u32, u32, u32)>, MemFault> {
    spawn_body_in(m, handle, &PROVIDERS)
}

/// [`spawn_body`] against a given provider set: the retail table first,
/// then the providers for a level the table does not know.
pub fn spawn_body_in(
    m: &dyn GuestMemory,
    handle: u32,
    providers: &Providers,
) -> Result<Option<(u32, u32, u32)>, MemFault> {
    let Some((p, hero_el, hero)) = seat_of(m, handle)? else {
        return Ok(None);
    };
    let body = match roster_of(hero) {
        Some(r) => r.body(p.index, hero),
        None => providers.seat(m, p.index, hero).and_then(|l| l.body),
    };
    let Some(body) = body else {
        return Ok(None);
    };
    if body == hero {
        return Ok(None); // the hero's own body is the stock one
    }
    let player_at = player_address(m, &p)?;
    Ok(Some((player_at, body, hero_el)))
}

/// The armour colour a provider gives the player's seat: the byte's
/// address in the player's look and the colour index. Retail levels
/// keep their players' own colours.
pub fn spawn_colour(m: &dyn GuestMemory, handle: u32) -> Result<Option<(u32, u8)>, MemFault> {
    spawn_colour_in(m, handle, &PROVIDERS)
}

/// [`spawn_colour`] against a given provider set.
pub fn spawn_colour_in(
    m: &dyn GuestMemory,
    handle: u32,
    providers: &Providers,
) -> Result<Option<(u32, u8)>, MemFault> {
    let Some((p, _, hero)) = seat_of(m, handle)? else {
        return Ok(None);
    };
    if roster_of(hero).is_some() {
        return Ok(None);
    }
    let Some(primary) = providers.seat(m, p.index, hero).and_then(|l| l.primary) else {
        return Ok(None);
    };
    let at = player_address(m, &p)?
        .wrapping_add(crate::appearance::PLAYER_LOOK)
        .wrapping_add(crate::appearance::Field::Primary.byte() as u32);
    Ok(Some((at, primary)))
}

/// The starting profile a provider gives the player's seat, for the
/// spawn's profile application ([`CoopRoster`] rewrites the profile the
/// spawn passes to `UNIT_PROFILE_APPLY`). Retail levels keep theirs.
pub fn spawn_profile(m: &dyn GuestMemory, handle: u32) -> Result<Option<i16>, MemFault> {
    spawn_profile_in(m, handle, &PROVIDERS)
}

/// [`spawn_profile`] against a given provider set.
pub fn spawn_profile_in(
    m: &dyn GuestMemory,
    handle: u32,
    providers: &Providers,
) -> Result<Option<i16>, MemFault> {
    let Some((p, _, hero)) = seat_of(m, handle)? else {
        return Ok(None);
    };
    if roster_of(hero).is_some() {
        return Ok(None);
    }
    Ok(providers.profile(m, p.index, hero))
}

/// The campaign player of `handle`, with the hero element and datum.
fn seat_of(m: &dyn GuestMemory, handle: u32) -> Result<Option<(Player, u32, u32)>, MemFault> {
    if !is_campaign(m) {
        return Ok(None);
    }
    let Some(p) = players(m).into_iter().find(|p| p.handle == handle) else {
        return Ok(None);
    };
    let Some((hero_el, hero)) = hero_element(m)? else {
        return Ok(None);
    };
    Ok(Some((p, hero_el, hero)))
}

/// The player's datum address in the players table.
fn player_address(m: &dyn GuestMemory, p: &Player) -> Result<u32, MemFault> {
    let hdr = m.u32(points::PLAYERS.base)?;
    let data = m.u32(hdr.wrapping_add(crate::coop_players::layout::ARRAY_DATA))?;
    Ok(data.wrapping_add(u32::from(p.index) * crate::coop_players::layout::PLAYER_SIZE))
}

/// The feature: the spawn window.
pub struct CoopRoster {
    arm: Arc<crate::coop_probe::Arm>,
}

impl CoopRoster {
    pub fn new(arm: Arc<crate::coop_probe::Arm>) -> CoopRoster {
        CoopRoster { arm }
    }
}

impl hooks::Feature for CoopRoster {
    fn manifest(&self) -> hooks::Manifest {
        hooks::Manifest::new(
            FEATURE,
            "Co-op over Live: each player a hero or a Sangheili armour of the level's own cast",
        )
        .doc("docs/live/coop/live-coop-clankers.md")
    }

    fn build(&self, b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
        // One entry per spawn running, written or not, so the after
        // pops its own (the rules' `set_body` window keeps the same
        // discipline).
        let swaps = Arc::new(Mutex::new(Vec::<(Option<Swap>, Option<(u32, u8)>)>::new()));
        // One entry per spawn running too: the seat's starting profile,
        // which the spawn's `UNIT_PROFILE_APPLY` takes in place of its own.
        let profiles = Arc::new(Mutex::new(Vec::<Option<i16>>::new()));
        let arm = Arc::clone(&self.arm);
        let open = Arc::clone(&swaps);
        let open_profiles = Arc::clone(&profiles);
        b.raw()
            .before(
                &points::PLAYER_SPAWN,
                "roster: the player's seat a hero or an armour",
                move |c| {
                    let mut swap = None;
                    let mut colour = None;
                    let mut profile = None;
                    if arm.active() {
                        if let Some(handle) = c.arg_u32("player") {
                            let rt = Arc::clone(c.ctx.runtime());
                            let mut mem = rt.memory();
                            let m: &mut dyn GuestMemory = &mut *mem;
                            match spawn_body(m, handle) {
                                Ok(Some((at, body, hero_el))) => match put(m, at, body, hero_el) {
                                    Ok(w) => swap = w,
                                    Err(e) => eprintln!("coop-roster: body not set: {e:?}"),
                                },
                                Err(e) => eprintln!("coop-roster: body not read: {e:?}"),
                                Ok(None) => {}
                            }
                            match spawn_profile(m, handle) {
                                Ok(p) => profile = p,
                                Err(e) => eprintln!("coop-roster: profile not read: {e:?}"),
                            }
                            // A provider's armour colour, the byte put back after.
                            match spawn_colour(m, handle) {
                                Ok(Some((at, v))) => match m.u8(at) {
                                    Ok(was) => match m.set_u8(at, v) {
                                        Ok(()) => colour = Some((at, was)),
                                        Err(e) => eprintln!("coop-roster: colour not set: {e:?}"),
                                    },
                                    Err(e) => eprintln!("coop-roster: colour not read: {e:?}"),
                                },
                                Err(e) => eprintln!("coop-roster: colour not read: {e:?}"),
                                Ok(None) => {}
                            }
                        }
                    }
                    open_profiles.lock().unwrap_or_else(|e| e.into_inner()).push(profile);
                    open.lock().unwrap_or_else(|e| e.into_inner()).push((swap, colour));
                    Ok(Flow::Continue)
                },
            )
            // Inside `coop_players`' spawn, which re-enters the spawn it
            // answers: both passes see the window, the second as open.
            // Inside the rules' `set_body` window too (each puts back
            // what it found, this one first).
            .after_feature(crate::coop_players::FEATURE)
            .after_feature(crate::feature_ids::RULES);
        // The profile the spawn applies is the seat's, while its window is open.
        let applying = Arc::clone(&profiles);
        b.raw().before(
            &points::UNIT_PROFILE_APPLY,
            "roster: the seat's starting profile",
            move |c| {
                let top = applying.lock().unwrap_or_else(|e| e.into_inner()).last().copied();
                if let Some(Some(profile)) = top {
                    c.cpu.eax = (c.cpu.eax & !0xffff) | u32::from(profile as u16);
                }
                Ok(Flow::Continue)
            },
        );
        let open = Arc::clone(&swaps);
        let closing = Arc::clone(&profiles);
        b.raw().after(
            &points::PLAYER_SPAWN,
            "roster: the player's own body again",
            move |c| {
                closing.lock().unwrap_or_else(|e| e.into_inner()).pop();
                let Some((swap, colour)) = open.lock().unwrap_or_else(|e| e.into_inner()).pop()
                else {
                    return Ok(());
                };
                if swap.is_none() && colour.is_none() {
                    return Ok(());
                }
                let rt = Arc::clone(c.ctx.runtime());
                let mut mem = rt.memory();
                if let Some(swap) = swap {
                    if let Err(e) = restore(&mut *mem, swap) {
                        eprintln!("coop-roster: a body was not put back: {e:?}");
                    }
                }
                if let Some((at, was)) = colour {
                    if let Err(e) = mem.set_u8(at, was) {
                        eprintln!("coop-roster: a colour was not put back: {e:?}");
                    }
                }
                Ok(())
            },
        );
        // The swap stack is empty whenever no spawn runs; the co-op arm
        // forbids snapshots for the session as its siblings do, and a
        // spawn's window is mid-flight beside it.
        let (arm, swaps) = (Arc::clone(&self.arm), Arc::clone(&swaps));
        b.snapshot(hooks::SnapshotPolicy::forbid_while(move || {
            arm.snapshot_live().or_else(|| {
                let open = swaps.lock().unwrap_or_else(|e| e.into_inner());
                (!open.is_empty()).then(|| "a spawn's body window is open".to_string())
            })
        }));
        Ok(())
    }
}

/// Adds the feature (on the co-op arm, beside `coop-players`).
pub fn install(registry: &mut hooks::Registry, arm: Arc<Arm>) -> anyhow::Result<bool> {
    registry
        .add(&CoopRoster::new(arm))
        .map_err(|e| anyhow::anyhow!("coop-roster: {e}"))
}

#[cfg(test)]
mod tests;
