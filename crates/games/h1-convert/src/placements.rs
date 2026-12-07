//! Halo 1 multiplayer placements as Halo 2 ones.
//!
//! [`spawn_points_and_flags`] turns the scenario's spawn points and netgame
//! flags into game-neutral records, each flag with its Halo 2 kind. Writing
//! them into a base map's scenario is the scenario editor's job
//! ([`crate::apply`]); the item and vehicle spawns are Halo 1 objects
//! ([`crate::convert::halo1`]).

use h1_map::H1Map;
use h1_map::scenario::{FlagKind, Multiplayer};

use crate::Result;

/// A Halo 2 netgame flag kind, by role; [`H2Flag::raw`] is the stored value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum H2Flag {
    /// Where a team's flag spawns.
    CtfFlagSpawn,
    /// Where a team returns the enemy flag.
    CtfFlagReturn,
    /// Oddball spawn.
    OddballSpawn,
    /// Teleporter entrance; its channel is written to the identifier
    /// (`+0x14`), which Halo 2 pairs entrances and exits by.
    TeleporterSource,
    /// Teleporter exit.
    TeleporterDestination,
    /// A King of the Hill hill marker.
    Hill,
    /// A race checkpoint; its team field is its number on the track (Halo
    /// 1's race track flag's index, `0x000fc4b5`), which Race reads as the
    /// `race_checkpoint` label's number (`forge_doc::flag_label`).
    RaceCheckpoint,
}

impl H2Flag {
    /// The stored `u16` (`scnr+0x118` element `+0x10`). The values rest on
    /// what the disc shows (`tests/h2_scenario.rs`, all 12 multiplayer
    /// maps): 0 and 1 come once per team on every map, 4 is always neutral (team
    /// 8) and two or three per map, 7 and 8 come in equal numbers on the
    /// five maps that have them, 11 and up are runs of hill boundary
    /// points. Not yet confirmed from engine code. 6 is the race checkpoint
    /// of Halo 2's public tag definitions (S): no retail map has one, and
    /// no Halo 2 engine reads it (Halo 2's race engine, 5, is a stub).
    pub fn raw(self) -> u16 {
        match self {
            Self::CtfFlagSpawn => 0,
            Self::CtfFlagReturn => 1,
            Self::OddballSpawn => 4,
            Self::RaceCheckpoint => 6,
            Self::TeleporterSource => 7,
            Self::TeleporterDestination => 8,
            // The first King of the Hill hill.
            Self::Hill => 11,
        }
    }
}

/// A spawn point.
#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    /// Position.
    pub position: [f32; 3],
    /// Facing, radians.
    pub facing: f32,
    /// Team.
    pub team: u16,
}

/// A netgame flag.
#[derive(Debug, Clone, PartialEq)]
pub struct Flag {
    /// Position.
    pub position: [f32; 3],
    /// Facing, radians.
    pub facing: f32,
    /// Halo 2 kind.
    pub kind: H2Flag,
    /// Team, or teleporter channel, or hill number.
    pub team: u16,
}

/// A map's spawn points and netgame flags.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Player spawns.
    pub spawns: Vec<Spawn>,
    /// Netgame flags.
    pub flags: Vec<Flag>,
    /// What was left out and why, one line each.
    pub dropped: Vec<String>,
}

/// H1 0x9032d recognizes exactly -1 before indexing the palette. A valid
/// entry can itself contain a null tag (0x9038e).
pub fn placement_entry<'a, T>(
    map: &str,
    kind: &str,
    row: usize,
    index: i16,
    palette: &'a [T],
) -> Result<Option<&'a T>> {
    if index == -1 {
        return Ok(None);
    }
    palette.get(index as usize).map(Some).ok_or_else(|| {
        crate::Error::no_rebuild(
            map,
            format!("{kind} placement {row}"),
            format!("palette index {index} outside {} entries", palette.len()),
        )
    })
}

/// The flags a Halo 1 flag becomes (a Halo 1 CTF flag is both where the
/// flag spawns and where it's captured).
pub fn h2_flags(kind: FlagKind) -> &'static [H2Flag] {
    match kind {
        FlagKind::CtfFlag => &[H2Flag::CtfFlagSpawn, H2Flag::CtfFlagReturn],
        FlagKind::OddballBall => &[H2Flag::OddballSpawn],
        FlagKind::TeleportFrom => &[H2Flag::TeleporterSource],
        FlagKind::TeleportTo => &[H2Flag::TeleporterDestination],
        FlagKind::HillFlag => &[H2Flag::Hill],
        FlagKind::RaceTrack => &[H2Flag::RaceCheckpoint],
        _ => &[],
    }
}

/// The race checkpoint numbers Halo 1 has: a race flag's index is a bit
/// of a 32-bit mask (`0x000fc4b9`).
pub const RACE_CHECKPOINTS: u16 = 32;

/// The spawn points and netgame flags of `mp`; a flag Halo 2 has no kind
/// for, and a race flag numbered past Halo 1's checkpoints, is in
/// [`Plan::dropped`].
pub fn spawn_points_and_flags(mp: &Multiplayer) -> Plan {
    let mut out = Plan {
        spawns: mp
            .starting_locations
            .iter()
            .map(|s| Spawn {
                position: s.position,
                facing: s.facing,
                team: s.team,
            })
            .collect(),
        ..Plan::default()
    };
    for f in &mp.flags {
        let kinds = h2_flags(f.kind);
        // Halo 1's race reads a race flag whose index is 0 to 31 alone
        // (`0x000fc4b9`): another is no checkpoint.
        if f.kind == FlagKind::RaceTrack && f.team >= RACE_CHECKPOINTS {
            out.dropped.push(format!(
                "flag {:?} {} at {:?}: Halo 1 races checkpoints 0 to {}",
                f.kind,
                f.team,
                f.position,
                RACE_CHECKPOINTS - 1
            ));
            continue;
        }
        if kinds.is_empty() {
            out.dropped
                .push(format!("flag {:?} at {:?}", f.kind, f.position));
        }
        for &kind in kinds {
            out.flags.push(Flag {
                position: f.position,
                facing: f.facing,
                kind,
                team: f.team,
            });
        }
    }
    out
}

pub(crate) fn vehicle_tag<'a>(
    map: &'a H1Map,
    mp: &Multiplayer,
    row: usize,
    vehicle: &h1_map::scenario::ObjectPlacement,
) -> Result<Option<&'a h1_map::Tag>> {
    let entry = placement_entry(
        &map.header().name,
        "vehicle",
        row,
        vehicle.palette,
        &mp.vehicle_palette,
    )?;
    let Some(r) = entry.filter(|r| !r.id.is_none()) else {
        return Ok(None);
    };
    let tag = map.tag(r.id).map_err(|e| {
        crate::Error::no_rebuild(&map.header().name, format!("vehicle placement {row}"), e)
    })?;
    if tag.group != h1_map::Group::new(b"vehi") {
        return Err(crate::Error::no_rebuild(
            &map.header().name,
            &tag.name,
            "expected vehicle",
        ));
    }
    Ok(Some(tag))
}
