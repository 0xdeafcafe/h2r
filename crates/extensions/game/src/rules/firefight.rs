//! Firefight on the rules runtime: the wave director's VM, built from a
//! definition, and the host that runs it (docs/game/rules-engine-modes.md,
//! "Firefight: waves of AI").
//!
//! The director is a rules script (`content/modes/rules/firefight.rules`)
//! with the definition's tuning and tables as a generated module
//! (`::firefight::script::load`). [`FirefightHost`] owns that VM; the
//! Firefight feature's host log (`crate::firefight::host`) steps it each
//! tick and applies the commands it returns ([`FirefightHost::step`] reads
//! the game as a [`GameState`]).

use std::collections::{BTreeMap, BTreeSet};

use ::firefight::director::{Kill, SQUAD_SLOTS};
use ::firefight::script::{SLOT_LABEL, SLOT_OBJECT_BASE, ZONE_LABEL};
use ::firefight::script::SKULLS;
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

/// The drop pods as the kit has them (docs/game/firefight.md, "Drop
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

/// The drop ships as the kit has them (docs/game/firefight.md, "The drop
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
            arrival: [Arrival::Auto, Arrival::Foot, Arrival::Ship, Arrival::Pod]
                .into_iter()
                .find(|a| a.number() == *arrival)?,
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
