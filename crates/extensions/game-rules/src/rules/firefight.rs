//! Firefight on the rules runtime: the wave director's VM, built from a
//! definition, and the host that runs it (docs/formats/rules/rules-engine-modes.md,
//! "Firefight: waves of AI").
//!
//! The director is a rules script (`content/modes/rules/firefight.rules`)
//! with the definition's tuning and tables as a generated module
//! (`::firefight::script::load`). [`FirefightHost`] owns that VM; the
//! Firefight feature's host log (`crate::firefight::host`) steps it each
//! tick and applies the commands it returns ([`FirefightHost::step`] reads
//! the game as a [`GameState`]).

use std::collections::{BTreeMap, BTreeSet};

use ::firefight::director::{Kill, Phase, PlayerState, SQUAD_SLOTS, Slot, State};
use ::firefight::script::{SLOT_LABEL, SLOT_OBJECT_BASE, ZONE_LABEL};
use ::firefight::script::{
    BONUS, CLEANUP, DONE, FIGHTING, INTERMISSION, SKULLS, SPAWNING, WARMUP,
};
use ::firefight::{Arrival, Command, MAX_TEAMS, Outcome, PlayerKill, ScoreReason, ShipKind, Skull};
use ::rules::caps::id;
use ::rules::vm::{Arg, Call, Game as VmGame, Input, Placed};
use ::firefight::script::{self, ScriptRefusal};
use ::firefight::{Def, Settings};
use ::rules::vm::{RulesExt, ScriptError, Vm};

/// The Firefight director's VM, with the definition it was built from.
pub struct FirefightHost {
    def: Def,
    vm: Vm,
    teams: u8,
}

impl FirefightHost {
    /// Start a match: build the VM from the definition's rules script. The
    /// definition must be structurally valid.
    pub fn start(def: Def, settings: Settings) -> Result<Self, ScriptRefusal> {
        let ir = script::load(&def)?;
        let seed = script::match_seed(&def, &ir, settings.seed)?;
        let bits = script::options(&ir, &settings);
        Ok(Self {
            teams: def.teams,
            vm: Vm::new(ir, bits, seed)?,
            def,
        })
    }

    /// Resume from saved VM state, e.g. a film key or a host handover.
    pub fn resume(def: Def, settings: &Settings, ext: RulesExt) -> Result<Self, ScriptRefusal> {
        let ir = script::load(&def)?;
        let bits = script::options(&ir, settings);
        Ok(Self {
            teams: def.teams,
            vm: Vm::resume(ir, bits, ext)?,
            def,
        })
    }

    /// The definition the script was built from.
    pub fn def(&self) -> &Def {
        &self.def
    }

    /// The definition's player teams: 1, or 2.
    pub fn teams(&self) -> u8 {
        self.teams
    }

    pub fn vm(&self) -> &Vm {
        &self.vm
    }

    /// The VM state: what `SimExt` carries for the mode.
    pub fn ext(&self) -> &RulesExt {
        self.vm.ext()
    }

    /// The script error that stopped the VM, if one did.
    pub fn error(&self) -> Option<ScriptError> {
        self.vm.ext().stopped
    }


    /// Advance one tick. The host fires
    /// `on init` once, `on join` for each player present for the first
    /// time (in slot order), `on actor_kill` and `on actor_assist` for each
    /// kill in event order, `on kill` for each player killed by a player,
    /// then the per-tick group; every call the script makes is a host-log
    /// [`Command`] ([`command`]), returned in program order. A call no command
    /// stands for is a gap in the host and panics, naming the call.
    pub fn step(&mut self, tick: u32, seen: &GameState) -> Vec<Command> {
        let mut host = Reads {
            seen,
            present: present(seen),
            teams: self.teams,
            out: Vec::new(),
        };
        self.vm.begin_tick(tick);
        if self.vm.global("started") == Some(0) {
            self.vm.fire(&mut host, Input::Init);
        }
        let joining: Vec<u8> = host
            .present
            .keys()
            .copied()
            .filter(|&slot| self.vm.player_var(slot, "registered") == Some(0))
            .collect();
        for slot in joining {
            self.vm.fire(&mut host, Input::Join(slot));
        }
        for kill in &seen.kills {
            self.vm.fire(
                &mut host,
                Input::ActorKill {
                    killer: kill.killer,
                    class: kill.class.clone(),
                },
            );
            if kill.assist.is_some() {
                self.vm.fire(
                    &mut host,
                    Input::ActorAssist {
                        killer: kill.killer,
                        assist: kill.assist,
                        class: kill.class.clone(),
                    },
                );
            }
        }
        for kill in &seen.player_kills {
            self.vm.fire(
                &mut host,
                Input::Kill {
                    victim: kill.victim,
                    killer: kill.killer,
                },
            );
        }
        self.vm.update(&mut host);
        self.vm.flush_queue(&mut host);
        host.out
            .iter()
            .map(|call| {
                command(call).unwrap_or_else(|| panic!("Firefight: no host command for script call {call:?}"))
            })
            .collect()
    }

    /// The director's state, read back from the script's variables.
    pub fn state(&self) -> State {
        let g = |name: &str| self.vm.global(name).unwrap_or(0);
        let at = g("phase_tick") as u32;
        let phase = match g("phase") {
            WARMUP => Phase::Warmup { until: at },
            SPAWNING => Phase::Spawning,
            FIGHTING => Phase::Fighting,
            CLEANUP => Phase::Cleanup { since: at },
            INTERMISSION => Phase::Intermission { until: at },
            BONUS => Phase::Bonus { until: at },
            DONE => Phase::Done,
            // A phase the script never writes reads as finished.
            _ => Phase::Done,
        };
        let slots = std::array::from_fn(|s| {
            let object = SLOT_OBJECT_BASE + s as u32;
            let field = |name| self.vm.object_var(object, name).unwrap_or(0);
            let mode = field("squad_state");
            let since = field("squad_tick") as u32;
            match mode {
                1 | 2 => Slot::Placed {
                    count: field("squad_count") as u16,
                    alive: field("squad_remaining") as u16,
                    seen: mode == 2,
                    placed_at: since,
                    target: field("squad_side") as u8,
                    ally: field("squad_ally") > 0,
                },
                3 => Slot::Draining { since },
                _ => Slot::Free,
            }
        });
        let mut players = BTreeMap::new();
        for slot in 0..16u8 {
            if self.vm.player_var(slot, "registered") == Some(1) {
                players.insert(
                    slot,
                    PlayerState {
                        lives: self.vm.player_var(slot, "remaining_lives").unwrap_or(0) as u16,
                        respawning: self.vm.player_var(slot, "respawning") == Some(1),
                        team: self.vm.player_var(slot, "side").unwrap_or(0) as u8,
                    },
                );
            }
        }
        let mask = g("skulls");
        let skulls: BTreeSet<Skull> = SKULLS
            .iter()
            .enumerate()
            .filter(|&(k, _)| mask & (1 << k) != 0)
            .map(|(_, &s)| s)
            .chain((g("iron") == 1).then_some(Skull::Iron))
            .collect();
        State {
            phase,
            set: g("set_index") as u8,
            round: g("round") as u8,
            wave: g("wave") as u8,
            next_squad: g("next_squad") as u8,
            wave_actors: g("wave_actors") as u16,
            slots,
            pools: [g("pool_0") as u16, g("pool_1") as u16],
            scores: [g("score_0") as u32, g("score_1") as u32],
            players,
            skulls,
            rng: self.vm.ext().rng,
            started: g("started") == 1,
        }
    }

    /// Record a skull switched from outside the script (an operator's
    /// `Skull`, once the host has applied it) in the script's `skulls`
    /// mask, one bit a skull in [`SKULLS`]' order. The mask is the
    /// director's skulls: the HUD's slots ([`FirefightHost::state`]), the
    /// score's skull factor and the script's own switching read it. The
    /// script sets the bits of its own entries as it makes them, so the
    /// host records none of those. A skull switched off is no longer one
    /// the bonus round added (`bonus_added`), so the round's end does not
    /// take its bit a second time. `false`: the script keeps no bit for
    /// the skull (Iron is the `iron` rule), and nothing is written.
    pub fn set_skull(&mut self, skull: Skull, on: bool) -> bool {
        let Some(k) = SKULLS.iter().position(|&s| s == skull) else {
            return false;
        };
        let Some(mask) = self.vm.global("skulls") else {
            return false;
        };
        let bit = 1i32 << k;
        let next = if on { mask | bit } else { mask & !bit };
        if next != mask {
            self.vm.set_global("skulls", next);
        }
        let added = self.vm.global("bonus_added").unwrap_or(0);
        if !on && added & bit != 0 {
            self.vm.set_global("bonus_added", added & !bit);
        }
        true
    }

    /// Set a team's shared pool from outside the script: a `TeamLives` the
    /// host applies, an operator's among them. The engine keeps no team
    /// pool, so the script's `pool_<team>` is the pool: the next step
    /// spends respawns from it, and a team at 0 waits for the wave to end.
    /// Refused for a team the definition does not have, and when lives are
    /// not shared.
    pub fn set_team_pool(&mut self, team: u8, pool: u16) -> std::result::Result<(), String> {
        if team >= self.def.teams {
            return Err(format!(
                "the match has {} player team(s), not team {team}",
                self.def.teams
            ));
        }
        if !self.def.lives.shared {
            return Err("lives are each player's own, not a team's pool".into());
        }
        if self.vm.set_global(&format!("pool_{team}"), i32::from(pool)) {
            Ok(())
        } else {
            Err(format!("the script keeps no pool for team {team}"))
        }
    }

    /// Set the shared pool of one team (`player` none) or a player's own
    /// lives from outside the script: a `Lives` the host applies. Refused
    /// where the definition keeps no such count: a shared pool with two
    /// teams (that is `TeamLives`), a player's own lives when lives are
    /// shared, and a player the script has not seen.
    pub fn set_lives(&mut self, player: Option<u8>, pool: u16) -> std::result::Result<(), String> {
        let shared = self.def.lives.shared;
        match player {
            None if !shared => Err("lives are each player's own: name the player".into()),
            None if self.teams > 1 => {
                Err("with two teams each team has its own pool: set it with team_lives".into())
            }
            None => self
                .vm
                .set_global("pool_0", i32::from(pool))
                .then_some(())
                .ok_or_else(|| "the script keeps no shared pool".to_string()),
            Some(_) if shared => Err("lives are a shared pool, not each player's own".into()),
            Some(slot) => {
                if self.vm.player_var(slot, "registered") != Some(1) {
                    return Err(format!("the director has not seen player {slot}"));
                }
                if self.vm.set_player_var(slot, "remaining_lives", i32::from(pool)) {
                    Ok(())
                } else {
                    Err(format!("the script keeps no lives for player {slot}"))
                }
            }
        }
    }

    /// Enemy actors the script counts as alive: an ally is counted apart
    /// ([`FirefightHost::live_allies`]).
    pub fn live_actors(&self) -> u16 {
        self.live(false)
    }

    /// Ally actors the script counts as alive.
    pub fn live_allies(&self) -> u16 {
        self.live(true)
    }

    fn live(&self, allies: bool) -> u16 {
        self.state()
            .slots
            .iter()
            .map(|slot| match *slot {
                Slot::Placed { alive, ally, .. } if ally == allies => alive,
                _ => 0,
            })
            .sum()
    }

    /// Actors of the current wave not yet placed, at `players`.
    pub fn reserve(&self, players: u8) -> u16 {
        let state = self.state();
        let players = self.supported_players(players);
        let current = || {
            self.def
                .rounds
                .get(usize::from(state.round))?
                .waves
                .get(usize::from(state.wave))
        };
        current().map_or(0, |wave| {
            wave.squads[usize::from(state.next_squad).min(wave.squads.len())..]
                .iter()
                .map(|squad| squad.count.for_players(players))
                .sum()
        })
    }

    /// The live actor cap at a player count, clamped to the definition's tiers.
    pub fn cap(&self, players: u8) -> u16 {
        let players = self.supported_players(players);
        self.def.caps.for_players(players).unwrap_or(0)
    }

    /// Clamp a player count to the definition's tiers (1 to the last bound).
    fn supported_players(&self, players: u8) -> u8 {
        let largest = self
            .def
            .caps
            .live_actors_by_players
            .last()
            .map_or(1, |&(upper, _)| upper);
        players.clamp(1, largest.max(1))
    }
}

/// What the game shows this tick, read after the game tick
/// (`crate::firefight::host`): the state the director's VM answers from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameState {
    /// The players in the match by roster slot. Order does not matter.
    pub players: Vec<PlayerSeen>,
    /// Live actors in each kit squad slot.
    pub actors_alive_by_squad: [u16; SQUAD_SLOTS],
    /// The kit's drop zones in kit order.
    pub zones: Vec<ZoneSeen>,
    /// Actors killed this tick (`SimEvent::ActorKilled`), in event order.
    pub kills: Vec<Kill>,
    /// Players killed by players this tick, in event order. Only a kill
    /// across the two teams scores ([`::firefight::Scoring::player_kill`]).
    pub player_kills: Vec<PlayerKill>,
    /// The kit's drop ship and the zones it can fly to.
    pub ship: ShipSeen,
    /// The kit's drop pods and the zones they can fall to.
    pub pods: PodsSeen,
}

/// The drop pods as the kit has them (docs/formats/firefight/firefight.md, "Drop
/// pods"). A map without pods reads as the default: none free, no fall.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PodsSeen {
    /// Insertion pods parked and ready to fall.
    pub free: u8,
    /// Flood pods parked and ready to fall.
    pub free_flood: u8,
    /// Each kit zone, in kit order, has a fall.
    pub falls: Vec<bool>,
    /// The kit's classes whose `auto` arrival is a pod: every class that
    /// is not Covenant.
    pub classes: BTreeSet<String>,
    /// The Flood classes among them: they fall in Flood pods.
    pub flood_classes: BTreeSet<String>,
}

/// The drop ships as the kit has them (docs/formats/firefight/firefight.md, "The drop
/// ship"). A map without a ship reads as the default: none ready, no path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShipSeen {
    /// Each kind by [`ShipKind::index`]; a kind past the end is not there.
    pub kinds: Vec<KindSeen>,
    /// The kind each kit class arrives by: none for a class whose faction
    /// has no ship. A class not listed arrives by the Phantom.
    pub class_ships: BTreeMap<String, Option<ShipKind>>,
}

/// One kind of drop ship as the kit has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KindSeen {
    /// The kit's ship of the kind is a live vehicle in the world.
    pub ready: bool,
    /// Each kit zone, in kit order, has a flight path for the kind.
    pub paths: Vec<bool>,
}

impl ShipSeen {
    /// Only the Phantom, ready or not, with its zones' paths.
    pub fn phantom(ready: bool, paths: Vec<bool>) -> Self {
        Self::default().with(ShipKind::Phantom, ready, paths)
    }

    /// The kind set, the kinds before it left as they are.
    pub fn with(mut self, kind: ShipKind, ready: bool, paths: Vec<bool>) -> Self {
        if self.kinds.len() <= kind.index() {
            self.kinds.resize(kind.index() + 1, KindSeen::default());
        }
        self.kinds[kind.index()] = KindSeen { ready, paths };
        self
    }

    /// `class` arrives by `kind` (none: on foot).
    pub fn class(mut self, class: &str, kind: Option<ShipKind>) -> Self {
        self.class_ships.insert(class.to_owned(), kind);
        self
    }

    /// The ship `class` arrives by.
    pub fn ship_of(&self, class: &str) -> Option<ShipKind> {
        self.class_ships.get(class).copied().unwrap_or(Some(ShipKind::Phantom))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSeen {
    pub slot: u8,
    pub alive: bool,
    /// The player's game team. With two Firefight teams, team 0 is the
    /// first and every other team the second; with one, it is ignored.
    pub team: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneSeen {
    /// Some player has line of sight to the zone (the AI's visibility test).
    pub seen: bool,
    /// Distance from the players' centre in any fixed integer unit.
    pub distance: u32,
    /// Distance from each Firefight team's players' centre, in the same
    /// unit; `u32::MAX` for a team with no unit. Read with two teams only.
    pub team_distance: [u32; MAX_TEAMS],
    /// The roles the kit tags the zone with ([`::firefight::ZoneRole::bit`]); a
    /// zone of an auto-built kit has them all ([`::firefight::ALL_ZONE_ROLES`]).
    pub roles: u8,
}


/// A present player: alive, and the game team of its first entry.
#[derive(Clone, Copy)]
struct Seen {
    alive: bool,
    team: u8,
}

/// Present players by slot; a slot listed twice counts as alive if either
/// entry is, and keeps its first entry's team.
fn present(seen: &GameState) -> BTreeMap<u8, Seen> {
    let mut players = BTreeMap::new();
    for player in &seen.players {
        players
            .entry(player.slot)
            .or_insert(Seen {
                alive: false,
                team: player.team,
            })
            .alive |= player.alive;
    }
    players
}

/// The VM's `Game` over one tick's [`GameState`]: reads answer from it, and
/// each call the script makes is kept.
struct Reads<'a> {
    seen: &'a GameState,
    present: BTreeMap<u8, Seen>,
    teams: u8,
    out: Vec<Call>,
}

impl Reads<'_> {
    fn kind_seen(&self, kind: i32) -> Option<&KindSeen> {
        self.seen.ship.kinds.get(ShipKind::from_index(kind)?.index())
    }
}

impl VmGame for Reads<'_> {
    fn players(&self) -> Vec<u8> {
        self.present.keys().copied().collect()
    }

    fn teams(&self) -> Vec<u8> {
        (0..self.teams).collect()
    }

    fn labelled(&self, label: &str) -> Vec<Placed> {
        let (count, base) = match label {
            ZONE_LABEL => (self.seen.zones.len().min(12), 0),
            SLOT_LABEL => (SQUAD_SLOTS, SLOT_OBJECT_BASE),
            _ => return Vec::new(),
        };
        (0..count as u32)
            .map(|index| Placed { placement: index, object: base + index })
            .collect()
    }

    fn variant(&self, _field: &str) -> i32 {
        0
    }

    fn read(&mut self, call: &Call) -> i32 {
        let zone = |z: &u32| self.seen.zones.get(*z as usize);
        match (call.entry.id, call.args.as_slice()) {
            (id::ALIVE, [Arg::Player(Some(p))]) => {
                i32::from(self.present.get(p).is_some_and(|seen| seen.alive))
            }
            // A game team is 0 to 7; a present player's, else none.
            (id::TEAM_OF, [Arg::Player(Some(p))]) => self
                .present
                .get(p)
                .map_or(-1, |seen| i32::from(seen.team.min(7))),
            (id::PLAYER_OF, [Arg::Object(Some(slot))])
                if (SLOT_OBJECT_BASE..SLOT_OBJECT_BASE + SQUAD_SLOTS as u32).contains(slot) =>
            {
                (*slot - SLOT_OBJECT_BASE) as i32
            }
            (id::SQUAD_ALIVE, [Arg::Squad(s)]) => self
                .seen
                .actors_alive_by_squad
                .get(usize::from(*s))
                .map_or(0, |&n| i32::from(n)),
            // A mask of 0 names no role: every zone fits.
            (id::ZONE_HAS_ROLE, [Arg::Object(Some(z)), Arg::Int(mask)]) => zone(z)
                .map_or(0, |z| i32::from(*mask == 0 || i32::from(z.roles) & *mask != 0)),
            (id::ZONE_PATH, [Arg::Int(z), Arg::Int(kind)]) => i32::from(
                self.kind_seen(*kind)
                    .zip(usize::try_from(*z).ok())
                    .and_then(|(seen, z)| seen.paths.get(z))
                    .copied()
                    .unwrap_or(false),
            ),
            (id::SHIP_READY, [Arg::Int(kind)]) => {
                i32::from(self.kind_seen(*kind).is_some_and(|seen| seen.ready))
            }
            // The kind the class arrives by, -1 for none.
            (id::SQUAD_SHIP, [Arg::Class(Some(class))]) => self
                .seen
                .ship
                .ship_of(class)
                .map_or(-1, |kind| kind.index() as i32),
            (id::ZONE_FALL, [Arg::Int(z)]) => i32::from(
                usize::try_from(*z)
                    .ok()
                    .and_then(|z| self.seen.pods.falls.get(z))
                    .copied()
                    .unwrap_or(false),
            ),
            (id::PODS_FREE, [Arg::Class(Some(class))]) => i32::from(
                if self.seen.pods.flood_classes.contains(class) {
                    self.seen.pods.free_flood
                } else {
                    self.seen.pods.free
                },
            ),
            (id::POD_FLOOD, [Arg::Class(Some(class))]) => {
                i32::from(self.seen.pods.flood_classes.contains(class))
            }
            (id::POD_CLASS, [Arg::Class(Some(class))]) => {
                i32::from(self.seen.pods.classes.contains(class))
            }
            (id::ZONE_SEEN, [Arg::Object(Some(z))]) => zone(z).map_or(0, |z| i32::from(z.seen)),
            (id::ZONE_DISTANCE, [Arg::Object(Some(z))]) => {
                zone(z).map_or(0, |z| i32::try_from(z.distance).unwrap_or(i32::MAX))
            }
            (id::ZONE_TEAM_DISTANCE, [Arg::Object(Some(z)), Arg::Team(Some(t))]) => zone(z)
                .and_then(|z| z.team_distance.get(usize::from(*t)))
                .map_or(0, |&d| i32::try_from(d).unwrap_or(i32::MAX)),
            _ => 0,
        }
    }

    fn act(&mut self, call: &Call) {
        self.out.push(call.clone());
    }

    fn script_error(&mut self, _error: &ScriptError) {}
}

/// The command a script call stands for.
fn command(call: &Call) -> Option<Command> {
    let narrow_u8 = |v: i32| u8::try_from(v).ok();
    let narrow_u16 = |v: i32| u16::try_from(v).ok();
    Some(match (call.entry.id, call.args.as_slice()) {
        (
            id::PLACE_SQUAD_AT,
            [
                Arg::Squad(slot),
                Arg::Class(Some(class)),
                Arg::Int(count),
                Arg::Int(zone),
                Arg::Int(tier),
            ],
        ) => Command::PlaceSquad {
            slot: *slot,
            class: class.clone(),
            count: narrow_u16(*count)?,
            zone: narrow_u8(*zone)?,
            weapon_tier: narrow_u8(*tier)?,
            at: None,
        },
        (
            id::FF_DROP_SQUAD,
            [
                Arg::Squad(slot),
                Arg::Class(Some(class)),
                Arg::Int(count),
                Arg::Int(zone),
                Arg::Int(tier),
                Arg::Int(arrival),
                Arg::Int(ship),
            ],
        ) => Command::DropSquad {
            slot: *slot,
            class: class.clone(),
            count: narrow_u16(*count)?,
            zone: narrow_u8(*zone)?,
            weapon_tier: narrow_u8(*tier)?,
            arrival: Arrival::from_number(*arrival)?,
            ship: ShipKind::from_index(*ship)?,
        },
        (id::FF_SHIP_HOVER, [Arg::Int(ship), Arg::Bool(on)]) => Command::ShipHover {
            ship: ShipKind::from_index(*ship)?,
            on: *on,
        },
        (id::FF_SHIP_UNLOAD, [Arg::Int(ship)]) => Command::ShipUnload {
            ship: ShipKind::from_index(*ship)?,
        },
        (id::FF_SHIP_LEAVE, [Arg::Int(ship), Arg::Int(zone)]) => Command::ShipLeave {
            ship: ShipKind::from_index(*ship)?,
            zone: narrow_u8(*zone)?,
        },
        (id::HUNT, [Arg::Squad(slot)]) => Command::Hunt { slot: *slot },
        (id::ERASE_SQUAD, [Arg::Squad(slot)]) => Command::EraseSquad { slot: *slot },
        (id::FF_SET, [Arg::Int(index)]) => Command::Set {
            index: narrow_u8(*index)?,
        },
        (id::FF_ROUND, [Arg::Int(index)]) => Command::Round {
            index: narrow_u8(*index)?,
        },
        (id::FF_WAVE, [Arg::Int(index)]) => Command::Wave {
            index: narrow_u8(*index)?,
        },
        (id::FF_SKULL, [Arg::Int(skull), Arg::Bool(on)]) => Command::Skull {
            id: SKULLS
                .iter()
                .chain([&Skull::Iron])
                .find(|&&s| s as i32 == *skull)
                .copied()?,
            on: *on,
        },
        (id::FF_BONUS, [Arg::Bool(on), Arg::Int(ticks)]) => Command::Bonus {
            on: *on,
            ticks: u32::try_from(*ticks).ok()?,
        },
        (id::FF_LIVES, [Arg::Player(player), Arg::Int(pool)]) => Command::Lives {
            player: *player,
            pool: narrow_u16(*pool)?,
        },
        (id::FF_SCORE, [Arg::Player(Some(player)), Arg::Int(points), Arg::Bool(assist)]) => {
            Command::Score {
                player: *player,
                points: u32::try_from(*points).ok()?,
                reason: if *assist {
                    ScoreReason::Assist
                } else {
                    ScoreReason::Kill
                },
            }
        }
        (id::FF_RESPAWN, [Arg::Player(Some(player))]) => Command::Respawn { player: *player },
        (id::FF_FINISH, [Arg::Bool(won)]) => Command::Finish {
            outcome: if *won { Outcome::Won } else { Outcome::Lost },
        },
        (id::FF_TARGET, [Arg::Squad(slot), Arg::Team(Some(team))]) => Command::Target {
            slot: *slot,
            team: *team,
        },
        (id::FF_ALLY, [Arg::Squad(slot), Arg::Team(Some(team))]) => Command::Ally {
            slot: *slot,
            team: *team,
        },
        (id::FF_TEAM_LIVES, [Arg::Team(Some(team)), Arg::Int(pool)]) => Command::TeamLives {
            team: *team,
            pool: narrow_u16(*pool)?,
        },
        (id::FF_PLAYER_SCORE, [Arg::Player(Some(player)), Arg::Int(points)]) => Command::Score {
            player: *player,
            points: u32::try_from(*points).ok()?,
            reason: ScoreReason::PlayerKill,
        },
        (id::FF_TEAM_FINISH, [Arg::Team(team)]) => Command::Finish {
            outcome: match *team {
                Some(team) => Outcome::TeamWon { team },
                None => Outcome::Draw,
            },
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
