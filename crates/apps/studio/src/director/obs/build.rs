//! Builds an [`Obs`] from the paired game, once a second.
//!
//! Reads go through [`GameLink`]; every read sits behind `has`. A missing
//! method or field makes its `Obs` fields `None` or empty and adds one word
//! to `Obs::gaps`; it never fails the sample. Disc text never enters
//! [`Obs`]: weapon and vehicle go through the two tables below.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use agent_proto::firefight::{Kit, State, method as ff};
use agent_proto::{CallError, Client, Endpoint};
use serde_json::{Value, json};

use super::pace::{PaceTracker, PlayerIn};
use super::{
    Budget, LastAction, Look, Obs, Pace, PaceTuning, Phase, PlayerObs, TeamObs, Threat, ZoneObs,
};
use crate::director::gate::GateTuning;

/// The most calls one sample makes (one sample a second).
pub const MAX_CALLS: u8 = 5;
/// The most zones, players, events and last actions an `Obs` carries.
const MAX_ZONES: usize = 12;
const MAX_PLAYERS: u8 = 4;
const MAX_EVENTS: usize = 8;
const MAX_LAST: usize = 4;
const EVENT_BYTES: usize = 60;
/// Seconds between `sim.ai.squads` reads and between `host.perf` reads.
const SQUADS_EVERY_S: u32 = 10;
const PERF_EVERY_S: u32 = 5;
/// An actor's `combat_status` at or above this is a fighting one (assumed:
/// alert and over; tuned in the demo, not a fact about the game).
const FIGHTING_FROM: i64 = 4;
/// Far means over this from every player.
const FAR_WU: f32 = 80.0;
/// A player within this of a zone has visited it.
const VISIT_WU: f32 = 15.0;
const LOOK_ZONE_DEG: f32 = 20.0;
const LOOK_ENEMY_DEG: f32 = 10.0;
/// Aim above this (sine of 30 degrees) is the sky.
const SKY_Z: f32 = 0.5;
const LOOKED_S: u32 = 30;
const IDLE_SPEED: f32 = 0.3;

/// Fixed vehicle class words by a lowercase substring of the game's name.
const VEHICLES: &[(&str, &str)] = &[
    ("warthog", "warthog"),
    ("scorpion", "scorpion"),
    ("ghost", "ghost"),
    ("banshee", "banshee"),
    ("wraith", "wraith"),
    ("mongoose", "mongoose"),
    ("pelican", "pelican"),
    ("phantom", "phantom"),
];

/// Fixed weapon class words by a lowercase substring of the game's name.
const WEAPONS: &[(&str, &str)] = &[
    ("battle_rifle", "br"),
    ("smg", "smg"),
    ("magnum", "magnum"),
    ("shotgun", "shotgun"),
    ("sniper", "sniper"),
    ("rocket", "rocket"),
    ("carbine", "carbine"),
    ("plasma_rifle", "plasma_rifle"),
    ("plasma_pistol", "plasma_pistol"),
    ("needler", "needler"),
    ("energy_sword", "sword"),
    ("beam_rifle", "beam_rifle"),
    ("brute_shot", "brute_shot"),
    ("fuel_rod", "fuel_rod"),
    ("flamethrower", "flame"),
];

/// A connection to a game: what the builder reads through.
pub trait GameLink {
    fn has(&self, method: &str) -> bool;
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String>;
}

/// [`GameLink`] over a live `agent_proto::Client`; lists `session.methods`
/// on connect.
pub struct ClientLink {
    client: Client,
    methods: Vec<String>,
    // A timed-out line may already be partly consumed. Incursion must
    // never issue another write or reconcile a receipt on that stream.
    incursion_timeout: Option<Duration>,
    timed_out: bool,
    /// The relay child of a lab game's connection, held while the link is.
    #[cfg(unix)]
    _relay: Option<crate::play::link::LabHold>,
}

impl ClientLink {
    pub fn connect(endpoint: &Endpoint) -> Result<ClientLink, String> {
        let mut link = Self::open(endpoint, None)?;
        link.discover()?;
        Ok(link)
    }

    pub(in crate::director) fn incursion(
        endpoint: &Endpoint,
        timeout: Duration,
    ) -> Result<(ClientLink, agent_proto::ConnectionShutdown), String> {
        let link = Self::open(endpoint, Some(timeout))?;
        let shutdown = link.client.shutdown_handle().map_err(|e| e.to_string())?;
        Ok((link, shutdown))
    }

    fn open(endpoint: &Endpoint, incursion_timeout: Option<Duration>) -> Result<Self, String> {
        // A lab game answers through the relay child (`play::link::lab_client`).
        #[cfg(unix)]
        let (client, relay) = if matches!(endpoint, Endpoint::Lab { .. }) {
            let (client, relay) = crate::play::link::lab_client(endpoint, Duration::from_secs(10))?;
            (client, Some(relay))
        } else {
            (Self::direct(endpoint)?, None)
        };
        #[cfg(not(unix))]
        let client = Self::direct(endpoint)?;
        if let Some(timeout) = incursion_timeout {
            client
                .set_timeout(Some(timeout))
                .map_err(|e| format!("{endpoint}: {e}"))?;
        }
        Ok(ClientLink {
            client,
            methods: Vec::new(),
            incursion_timeout,
            timed_out: false,
            #[cfg(unix)]
            _relay: relay,
        })
    }

    pub(in crate::director) fn discover(&mut self) -> Result<(), String> {
        let methods = self.call(agent_proto::method::METHODS, Value::Null)?;
        self.methods = serde_json::from_value(methods).map_err(|_| {
            "session.methods answered something other than a list of names".to_owned()
        })?;
        Ok(())
    }

    fn direct(endpoint: &Endpoint) -> Result<Client, String> {
        let client = Client::connect_with_timeout(endpoint, Some(Duration::from_secs(5)))
            .map_err(|e| format!("connecting to the paired game at {endpoint}: {e}"))?;
        client
            .set_timeout(Some(Duration::from_secs(10)))
            .map_err(|e| format!("{endpoint}: {e}"))?;
        Ok(client)
    }
}

impl GameLink for ClientLink {
    fn has(&self, method: &str) -> bool {
        self.methods.iter().any(|m| m == method)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if self.timed_out {
            return Err(format!(
                "{method}: Incursion connection expired after a timeout"
            ));
        }
        self.client.call(method, params).map_err(|e| match e {
            CallError::Rpc(e) => format!("{method}: {}", e.message),
            e if e.is_timeout() && self.incursion_timeout.is_some() => {
                self.timed_out = true;
                let timeout = self.incursion_timeout.unwrap();
                format!("{method}: Incursion socket timed out ({timeout:?} limit): {e}")
            }
            e => format!("{method}: {e}"),
        })
    }
}

/// What the map's kit gives the builder, read once.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalogue {
    /// Kit zones in kit order, at most 12: id and point.
    pub zones: Vec<(u8, [f32; 3])>,
    /// Each team's base point; index 0 is the player's.
    pub bases: Vec<[f32; 3]>,
    /// The scenario squads the director fills.
    pub slots: BTreeSet<u16>,
    /// Character palette row to class name.
    pub classes: BTreeMap<u16, String>,
}

impl Catalogue {
    pub fn read(link: &mut dyn GameLink) -> Result<Catalogue, String> {
        if !link.has(ff::KIT) {
            return Err(format!("the paired game does not list {}", ff::KIT));
        }
        let kit: Kit = serde_json::from_value(link.call(ff::KIT, Value::Null)?)
            .map_err(|e| format!("{} answered something else: {e}", ff::KIT))?;
        if !kit.kit {
            return Err("the loaded map carries no Firefight kit".to_owned());
        }
        Ok(Catalogue {
            zones: kit
                .zones
                .iter()
                .take(MAX_ZONES)
                .map(|z| (u8::try_from(z.index).unwrap_or(u8::MAX), z.point))
                .collect(),
            bases: kit.bases.clone(),
            slots: kit.slots.iter().flatten().copied().collect(),
            classes: kit
                .classes
                .iter()
                .map(|(name, row)| (*row, name.clone()))
                .collect(),
        })
    }
}

/// What the loop around the builder knows and the game does not.
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub plan: String,
    /// The plan's pace target for this wave.
    pub target: f32,
    pub threat_left: u16,
    pub actions_left_10s: u8,
    pub turns_left: u16,
    pub last: Vec<LastAction>,
    pub since_action: u32,
    /// Actors the director withdrew since the last sample (taken by it).
    pub withdrawn: u16,
}

#[derive(Debug, Default)]
struct Track {
    gone: bool,
    pos: VecDeque<(u32, [f32; 3])>,
    last_pos: Option<[f32; 3]>,
    losses: VecDeque<f32>,
    prev_hp: Option<f32>,
    prev_shield: Option<f32>,
    deaths: u8,
    last_death: Option<u32>,
    idle: u32,
}

/// One player's object as read.
#[derive(Default)]
struct Raw {
    alive: bool,
    pos: Option<[f32; 3]>,
    aim: Option<[f32; 3]>,
    hp: Option<f32>,
    shield: Option<f32>,
    vehicle: Option<String>,
    weapon: Option<String>,
    /// The player's biped object id, hex without a prefix.
    unit: Option<String>,
}

struct Actor {
    team: Option<i64>,
    squad: Option<u16>,
    status: i64,
    pos: Option<[f32; 3]>,
}

pub struct Builder {
    pub catalogue: Catalogue,
    pub gate: GateTuning,
    pub inputs: Inputs,
    /// Scenario squads with a live actor in the latest sample.
    pub live_squads: BTreeSet<u16>,
    /// The scenario squads the director itself filled, set by the loop
    /// before each sample (`gate::slots`): what `threat.mine` counts. The
    /// game's own script fills the other slots.
    pub mine_squads: BTreeSet<u16>,
    pace: PaceTracker,
    start_ms: Option<u64>,
    tracks: BTreeMap<u8, Track>,
    visited: BTreeSet<u8>,
    looked: BTreeMap<u8, u32>,
    live_prev: Option<u16>,
    last_kill: Option<u32>,
    last_spawn: Option<u32>,
    kills: VecDeque<(u32, u16)>,
    prev_phase: Option<Phase>,
    prev_round: Option<(u8, u8, u8)>,
    prev_skulls: Vec<String>,
    squads: Option<(u32, BTreeMap<u16, i64>)>,
    perf: Option<(u32, Option<f32>)>,
}

impl Builder {
    pub fn new(catalogue: Catalogue, tuning: PaceTuning) -> Builder {
        Builder {
            catalogue,
            gate: GateTuning::default(),
            inputs: Inputs::default(),
            live_squads: BTreeSet::new(),
            mine_squads: BTreeSet::new(),
            pace: PaceTracker::new(tuning),
            start_ms: None,
            tracks: BTreeMap::new(),
            visited: BTreeSet::new(),
            looked: BTreeMap::new(),
            live_prev: None,
            last_kill: None,
            last_spawn: None,
            kills: VecDeque::new(),
            prev_phase: None,
            prev_round: None,
            prev_skulls: Vec::new(),
            squads: None,
            perf: None,
        }
    }

    /// One sample. Fails only when `firefight.state` cannot be read or says
    /// no director runs; every other read that fails is a gap.
    pub fn sample(&mut self, link: &mut dyn GameLink, now_ms: u64) -> Result<Obs, String> {
        let start = *self.start_ms.get_or_insert(now_ms);
        let t = u32::try_from(now_ms.saturating_sub(start) / 1000).unwrap_or(u32::MAX);
        let mut used = 0u8;
        let mut gaps: BTreeSet<&'static str> = BTreeSet::new();
        let mut events: Vec<String> = Vec::new();

        if !link.has(ff::STATE) {
            return Err(format!("the paired game does not list {}", ff::STATE));
        }
        used += 1;
        let raw = link.call(ff::STATE, Value::Null)?;
        // The reply's stamp is the game's tick; the log's is its last entry's.
        let at_tick = raw["at"]["tick"].as_u64();
        let state: State = serde_json::from_value(raw)
            .map_err(|e| format!("{} answered something else: {e}", ff::STATE))?;
        let tick = at_tick
            .or_else(|| state.log.as_ref().map(|l| u64::from(l.tick)))
            .unwrap_or(0);
        let Some(dir) = state.director.as_ref() else {
            return Err(state
                .refused
                .clone()
                .unwrap_or_else(|| "no Firefight director runs".to_owned()));
        };
        let phase = parse_phase(&dir.phase)?;

        // The actors.
        let ai = ask(link, &mut used, "world.ai", json!({"movement": true}));
        let actors: Vec<Actor> = match &ai {
            Some(v) => v["actors"]
                .as_array()
                .map_or(Vec::new(), |a| a.iter().map(read_actor).collect()),
            None => Vec::new(),
        };
        self.live_squads = actors.iter().filter_map(|a| a.squad).collect();
        if ai.is_none() || (!actors.is_empty() && actors.iter().all(|a| a.pos.is_none())) {
            gaps.insert("ai");
        }
        let enemy = |a: &Actor| match (state.team, a.team) {
            (Some(e), Some(t)) => t == i64::from(e),
            (None, Some(t)) => t != 0,
            _ => true,
        };

        // The players.
        let n = dir.players.clamp(1, MAX_PLAYERS);
        let objects = link.has("world.object");
        let mut raws: Vec<(u8, Raw)> = Vec::new();
        for id in 0..n {
            if !objects {
                raws.push((
                    id,
                    Raw {
                        alive: true,
                        ..Raw::default()
                    },
                ));
                gaps.insert("vitals");
                continue;
            }
            if used >= MAX_CALLS {
                gaps.insert("players");
                continue;
            }
            used += 1;
            let raw = match link.call("world.object", json!({"id": format!("player.{id}")})) {
                Ok(v) => read_object(&v),
                Err(_) => Raw::default(),
            };
            raws.push((id, raw));
        }

        // Vitals: `world.object` has none, so read them from `sim.objects`.
        if raws
            .iter()
            .any(|(_, r)| r.unit.is_some() && r.hp.is_none() && r.shield.is_none())
            && let Some(v) = ask(link, &mut used, "sim.objects", json!({"kinds": ["bipd"]}))
        {
            let rows = v["objects"].as_array().or_else(|| v.as_array());
            for (_, raw) in raws.iter_mut() {
                let (Some(unit), Some(rows)) = (raw.unit.as_deref(), rows) else {
                    continue;
                };
                let want = format!("0x{unit}");
                if let Some(row) = rows
                    .iter()
                    .find(|r| r["id"].as_str() == Some(want.as_str()))
                {
                    let vit = &row["vitality"];
                    raw.hp = vit["body"].as_f64().map(|v| v as f32);
                    raw.shield = vit["shield"].as_f64().map(|v| v as f32);
                }
            }
        }

        // The squads, for classes.
        if link.has("sim.ai.squads")
            && self
                .squads
                .as_ref()
                .is_none_or(|(at, _)| t >= at + SQUADS_EVERY_S)
        {
            if let Some(v) = ask(link, &mut used, "sim.ai.squads", Value::Null) {
                let map = v["squads"]
                    .as_array()
                    .map(|rows| {
                        rows.iter()
                            .filter_map(|r| {
                                Some((
                                    u16::try_from(r["index"].as_u64()?).ok()?,
                                    r["character"].as_i64()?,
                                ))
                            })
                            .collect::<BTreeMap<_, _>>()
                    })
                    .unwrap_or_default();
                self.squads = Some((t, map));
            }
        }
        let squads = self.squads.as_ref().map(|(_, m)| m);
        if squads.is_none() || self.catalogue.classes.is_empty() {
            gaps.insert("classes");
        }

        // The frame time.
        if link.has("host.perf") {
            if self
                .perf
                .as_ref()
                .is_none_or(|(at, _)| t >= at + PERF_EVERY_S)
            {
                if let Some(v) = ask(link, &mut used, "host.perf", Value::Null) {
                    self.perf = Some((t, v["line"].as_str().and_then(p99_from_line)));
                }
            }
        }
        let frame_ms_p99 = self.perf.as_ref().and_then(|(_, p)| *p);
        if frame_ms_p99.is_none() {
            gaps.insert("perf");
        }
        if self.catalogue.zones.is_empty() || self.catalogue.bases.is_empty() {
            gaps.insert("kit");
        }

        // Each player.
        let mut players: Vec<PlayerObs> = Vec::new();
        let mut pace_in: Vec<PlayerIn> = Vec::new();
        // Position, reference speed floor and speed of each living player.
        let mut spots: Vec<([f32; 3], f32)> = Vec::new();
        let mut alive_n = 0u8;
        let mut looked_now: BTreeSet<u8> = BTreeSet::new();
        let tune = self.pace.tuning().clone();
        for (id, raw) in &raws {
            let tr = self.tracks.entry(*id).or_default();
            let alive = raw.alive;
            let died_now = !tr.gone && !alive;
            if died_now {
                tr.deaths = tr.deaths.saturating_add(1);
                tr.last_death = Some(t);
                tr.pos.clear();
                tr.prev_hp = None;
                tr.prev_shield = None;
                events.push(format!("player {id} down"));
            } else if alive && tr.gone {
                events.push(format!("player {id} up"));
            }
            tr.gone = !alive;
            if alive {
                alive_n += 1;
            }
            let pos = raw.pos.or(tr.last_pos);
            if raw.pos.is_some() {
                tr.last_pos = raw.pos;
            }
            let hp = raw.hp.map(|v| v.clamp(0.0, 1.0));
            let shield = raw.shield.map(|v| v.clamp(0.0, 1.0));
            let vitals_known = hp.is_some() || shield.is_some();
            let mut lost = 0.0f32;
            if alive && vitals_known {
                if let (Some(p), Some(h)) = (tr.prev_hp, hp) {
                    lost += (p - h).max(0.0);
                }
                if let (Some(p), Some(s)) = (tr.prev_shield, shield) {
                    lost += (p - s).max(0.0);
                }
                tr.prev_hp = hp;
                tr.prev_shield = shield;
            } else if alive {
                gaps.insert("vitals");
            }
            if tr.losses.len() == 10 {
                tr.losses.pop_front();
            }
            tr.losses.push_back(lost);
            let hit_10s: f32 = tr.losses.iter().sum();

            if alive && let Some(p) = raw.pos {
                if tr.pos.len() == 6 {
                    tr.pos.pop_front();
                }
                tr.pos.push_back((t, p));
            }
            let speed = path_speed(&tr.pos);
            if speed < IDLE_SPEED && lost <= 0.0 {
                tr.idle = tr.idle.saturating_add(1);
            } else {
                tr.idle = 0;
            }

            let (zone, zone_wu, base_wu) = match pos {
                Some(p) if !self.catalogue.zones.is_empty() => {
                    let (z, d) = nearest_zone(&self.catalogue.zones, p);
                    let base = self.catalogue.bases.first().map_or(0.0, |b| dist(*b, p));
                    (z, d, base)
                }
                _ => (0, 0.0, 0.0),
            };
            if let Some(p) = pos {
                for (zid, zp) in &self.catalogue.zones {
                    if dist(*zp, p) <= VISIT_WU {
                        self.visited.insert(*zid);
                    }
                }
            }

            // Look.
            let mut look_zone = None;
            let mut look_at = Look::Away;
            if let (true, Some(p), Some(aim)) = (alive, pos, raw.aim.and_then(unit)) {
                let mut best: Option<(u8, f32)> = None;
                for (zid, zp) in &self.catalogue.zones {
                    let a = angle_deg(aim, sub(*zp, p));
                    if a <= LOOK_ZONE_DEG && best.is_none_or(|(_, b)| a < b) {
                        best = Some((*zid, a));
                    }
                }
                look_zone = best.map(|(z, _)| z);
                let enemy_in_cone = actors
                    .iter()
                    .filter(|a| enemy(a))
                    .filter_map(|a| a.pos)
                    .any(|ap| angle_deg(aim, sub(ap, p)) <= LOOK_ENEMY_DEG);
                look_at = if enemy_in_cone {
                    Look::Enemy
                } else if look_zone.is_some() {
                    Look::Zone
                } else if aim[2] > SKY_Z {
                    Look::Sky
                } else {
                    Look::Away
                };
                if let Some(z) = look_zone {
                    looked_now.insert(z);
                }
            } else if alive && raw.aim.is_none() {
                gaps.insert("look");
            }

            let vehicle = raw.vehicle.as_deref().map(|s| class_word(s, VEHICLES));
            let in_vehicle = vehicle.is_some();
            let near_wu = if in_vehicle {
                tune.near_vehicle_wu
            } else {
                tune.near_foot_wu
            };
            let near = match pos {
                Some(p) if alive => actors
                    .iter()
                    .filter(|a| enemy(a))
                    .filter_map(|a| a.pos)
                    .filter(|ap| dist(*ap, p) <= near_wu)
                    .count(),
                _ => 0,
            };
            pace_in.push(PlayerIn {
                id: *id,
                alive,
                died_now,
                lost: vitals_known.then_some(lost),
                shield_zero: shield == Some(0.0),
                near: u16::try_from(near).unwrap_or(u16::MAX),
            });
            if alive && let Some(p) = pos {
                let floor = if in_vehicle {
                    self.gate.vehicle_wu_s
                } else {
                    self.gate.foot_wu_s
                };
                spots.push((p, speed.max(floor)));
            }
            players.push(PlayerObs {
                id: *id,
                alive,
                hp,
                shield,
                zone,
                zone_wu,
                base_wu,
                vehicle,
                weapon: raw.weapon.as_deref().map(|s| class_word(s, WEAPONS)),
                speed,
                hit_10s,
                deaths: tr.deaths,
                since_death: t.saturating_sub(tr.last_death.unwrap_or(0)),
                idle: tr.idle,
                look_zone,
                look_at,
                pos,
            });
        }
        for z in looked_now {
            self.looked.insert(z, t);
        }

        // Zones.
        let enemies: Vec<&Actor> = actors.iter().filter(|a| enemy(a)).collect();
        let mut zones: Vec<ZoneObs> = Vec::new();
        for (zid, zp) in &self.catalogue.zones {
            let nearest = spots
                .iter()
                .map(|(p, v)| (dist(*p, *zp), *v))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let (player_wu, reach_s) = match nearest {
                Some((d, v)) => (d, d / v.max(f32::EPSILON)),
                None => (0.0, 0.0),
            };
            let count = enemies
                .iter()
                .filter_map(|a| a.pos)
                .filter(|ap| nearest_zone(&self.catalogue.zones, *ap).0 == *zid)
                .count();
            zones.push(ZoneObs {
                id: *zid,
                player_wu,
                reach_s,
                actors: u16::try_from(count).unwrap_or(u16::MAX),
                looked_30s: self
                    .looked
                    .get(zid)
                    .is_some_and(|at| t.saturating_sub(*at) < LOOKED_S),
                visited: self.visited.contains(zid),
            });
        }

        // The threat.
        let mut by_class: BTreeMap<String, u16> = BTreeMap::new();
        if let Some(squads) = squads {
            for a in &enemies {
                let class = a
                    .squad
                    .and_then(|s| squads.get(&s))
                    .and_then(|row| u16::try_from(*row).ok())
                    .and_then(|row| self.catalogue.classes.get(&row));
                if let Some(c) = class {
                    *by_class.entry(c.clone()).or_default() += 1;
                }
            }
        }
        let mine = enemies
            .iter()
            .filter(|a| a.squad.is_some_and(|s| self.mine_squads.contains(&s)))
            .count();
        let engaging = enemies.iter().filter(|a| a.status >= FIGHTING_FROM).count();
        let player_pts: Vec<[f32; 3]> = spots.iter().map(|(p, _)| *p).collect();
        let nearest_wu = enemies
            .iter()
            .filter_map(|a| a.pos)
            .flat_map(|ap| player_pts.iter().map(move |p| dist(ap, *p)))
            .min_by(f32::total_cmp);
        let far = enemies
            .iter()
            .filter_map(|a| a.pos)
            .filter(|ap| {
                !player_pts.is_empty() && player_pts.iter().all(|p| dist(*ap, *p) > FAR_WU)
            })
            .count();
        // The script's count leaves out squads placed by `firefight.command`
        // (`game_rules::rules::firefight`, `live`), so the enemies seen win
        // when there are more of them.
        let live = dir
            .live_actors
            .max(u16::try_from(enemies.len()).unwrap_or(u16::MAX));
        let threat = Threat {
            live,
            cap: dir.cap,
            reserve: dir.reserve,
            allies: dir.live_allies,
            mine: u16::try_from(mine).unwrap_or(u16::MAX),
            by_class,
            engaging: u16::try_from(engaging).unwrap_or(u16::MAX),
            nearest_wu,
            far: u16::try_from(far).unwrap_or(u16::MAX),
        };

        // Kills and spawns from `live`.
        let withdrawn = std::mem::take(&mut self.inputs.withdrawn);
        if let Some(prev) = self.live_prev {
            if live < prev {
                let killed = (prev - live).saturating_sub(withdrawn);
                if killed > 0 {
                    self.last_kill = Some(t);
                    self.kills.push_back((t, killed));
                    events.push(format!("{killed} killed"));
                }
            } else if live > prev {
                self.last_spawn = Some(t);
            }
        }
        self.live_prev = Some(live);
        while self
            .kills
            .front()
            .is_some_and(|(at, _)| t.saturating_sub(*at) >= 30)
        {
            self.kills.pop_front();
        }
        let kills_30s = self.kills.iter().map(|(_, k)| u32::from(*k)).sum::<u32>();

        // Changes since the last sample.
        if self.prev_phase.is_some_and(|p| p != phase) {
            events.push(format!("phase {}", dir.phase));
        }
        self.prev_phase = Some(phase);
        let round = (dir.set, dir.round, dir.wave);
        if self.prev_round.is_some_and(|r| r != round) {
            events.push(format!("wave {}.{}.{}", round.0, round.1, round.2));
        }
        self.prev_round = Some(round);
        for s in &dir.skulls {
            if !self.prev_skulls.contains(s) {
                events.push(format!("skull on {s}"));
            }
        }
        for s in &self.prev_skulls {
            if !dir.skulls.contains(s) {
                events.push(format!("skull off {s}"));
            }
        }
        self.prev_skulls = dir.skulls.clone();
        events.truncate(MAX_EVENTS);
        for e in &mut events {
            clip(e, EVENT_BYTES);
        }

        let reading = self.pace.step(&pace_in);
        let team = TeamObs {
            lives: dir.pools.first().copied().unwrap_or(0),
            score: dir.scores.first().copied().unwrap_or(0),
            alive: alive_n,
            down: u8::try_from(raws.len())
                .unwrap_or(u8::MAX)
                .saturating_sub(alive_n),
            skulls: dir.skulls.clone(),
        };
        let last_from = self.inputs.last.len().saturating_sub(MAX_LAST);
        Ok(Obs {
            v: 1,
            t,
            tick,
            phase,
            set: dir.set,
            round: dir.round,
            wave: dir.wave,
            plan: self.inputs.plan.clone(),
            team,
            players,
            zones,
            threat,
            pace: Pace {
                now: reading.now,
                avg_30s: reading.avg_30s,
                avg_120s: reading.avg_120s,
                target: self.inputs.target,
                kills_30s: u16::try_from(kills_30s).unwrap_or(u16::MAX),
                since_kill: t.saturating_sub(self.last_kill.unwrap_or(0)),
                since_spawn: t.saturating_sub(self.last_spawn.unwrap_or(0)),
                since_action: self.inputs.since_action,
            },
            budget: Budget {
                actors_free: dir.cap.saturating_sub(live.saturating_add(dir.live_allies)),
                threat_left: self.inputs.threat_left,
                actions_left_10s: self.inputs.actions_left_10s,
                turns_left: self.inputs.turns_left,
                frame_ms_p99,
            },
            last: self.inputs.last[last_from..].to_vec(),
            events,
            gaps: gaps.into_iter().map(str::to_owned).collect(),
        })
    }
}

/// One read, behind `has` and the call budget; a failure is `None`.
fn ask(link: &mut dyn GameLink, used: &mut u8, method: &str, params: Value) -> Option<Value> {
    if *used >= MAX_CALLS || !link.has(method) {
        return None;
    }
    *used += 1;
    link.call(method, params).ok()
}

fn parse_phase(s: &str) -> Result<Phase, String> {
    Ok(match s {
        "warmup" => Phase::Warmup,
        "spawning" => Phase::Spawning,
        "fighting" => Phase::Fighting,
        "cleanup" => Phase::Cleanup,
        "intermission" => Phase::Intermission,
        "bonus" => Phase::Bonus,
        "done" => Phase::Done,
        other => {
            return Err(format!(
                "firefight.state names a phase this build does not know: {other}"
            ));
        }
    })
}

fn vec3(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([
        a.first()?.as_f64()? as f32,
        a.get(1)?.as_f64()? as f32,
        a.get(2)?.as_f64()? as f32,
    ])
}

fn read_actor(a: &Value) -> Actor {
    Actor {
        team: a["team"].as_i64(),
        squad: a["squad"].as_u64().and_then(|s| u16::try_from(s).ok()),
        status: a["combat_status"].as_i64().unwrap_or(0),
        pos: vec3(&a["movement"]["position"]),
    }
}

/// A `world.object` reply: `{at, object}`. The object is alive when it says
/// so, else when it has health above 0, else when it was found.
fn read_object(reply: &Value) -> Raw {
    let o = reply.get("object").unwrap_or(reply);
    let hp = o["body"]
        .as_f64()
        .or_else(|| o["health"].as_f64())
        .map(|v| v as f32);
    let shield = o["shield"].as_f64().map(|v| v as f32);
    let alive = match (o["alive"].as_bool(), o["dead"].as_bool()) {
        (Some(a), _) => a,
        (None, Some(d)) => !d,
        _ => hp.is_none_or(|h| h > 0.0),
    };
    Raw {
        alive,
        pos: vec3(&o["pos"]),
        aim: vec3(&o["forward"])
            .or_else(|| vec3(&o["aim"]))
            .or_else(|| vec3(&o["facing"])),
        hp,
        shield,
        vehicle: name_of(&o["vehicle"]),
        weapon: name_of(&o["weapon"]),
        unit: o["unit"]
            .as_str()
            .map(|u| u.trim_start_matches("0x").to_owned()),
    }
}

fn name_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Object(o) => o
            .get("name")
            .or_else(|| o.get("tag"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

/// The short class word for a game name; anything unlisted is `"other"`.
fn class_word(name: &str, table: &[(&str, &str)]) -> String {
    let lower = name.to_ascii_lowercase();
    table
        .iter()
        .find(|(needle, _)| lower.contains(needle))
        .map_or("other", |(_, word)| word)
        .to_owned()
}

/// The `p99` number in a host perf line (`... p99=18.4 ...`).
fn p99_from_line(line: &str) -> Option<f32> {
    let at = line.find("p99")? + 3;
    let rest = line[at..].trim_start_matches(|c: char| c == '=' || c == ':' || c.is_whitespace());
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn clip(s: &mut String, max: usize) {
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (n > 1e-6).then(|| [v[0] / n, v[1] / n, v[2] / n])
}

/// Degrees between a unit aim and a direction; 180 for a zero direction.
fn angle_deg(aim: [f32; 3], dir: [f32; 3]) -> f32 {
    match unit(dir) {
        Some(d) => (aim[0] * d[0] + aim[1] * d[1] + aim[2] * d[2])
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees(),
        None => 180.0,
    }
}

fn nearest_zone(zones: &[(u8, [f32; 3])], p: [f32; 3]) -> (u8, f32) {
    zones
        .iter()
        .map(|(id, zp)| (*id, dist(*zp, p)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, 0.0))
}

/// Ground distance walked over the kept positions, a second.
fn path_speed(pos: &VecDeque<(u32, [f32; 3])>) -> f32 {
    let (Some(first), Some(last)) = (pos.front(), pos.back()) else {
        return 0.0;
    };
    let dt = last.0.saturating_sub(first.0);
    if dt == 0 {
        return 0.0;
    }
    let walked: f32 = pos
        .iter()
        .zip(pos.iter().skip(1))
        .map(|(a, b)| ((b.1[0] - a.1[0]).powi(2) + (b.1[1] - a.1[1]).powi(2)).sqrt())
        .sum();
    walked / dt as f32
}
