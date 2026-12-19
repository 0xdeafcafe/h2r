//! The game worker is the sole writer. No Rush calls and no shared locks
//! held across geometry work, game waits, or publication.
use super::{
    Config, MenuOptions, Shared,
    creative::{self, Counts, Director},
    gate::{Action, Decision, Plan, Zone},
    place::{self, Design, MAX_INDEX, Place},
    watch::{Watch, remember},
};
use crate::director::{
    expedition::{
        driver::{self, Sample},
        publish::publish_while,
    },
    obs::GameLink,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::mpsc::SyncSender};

mod activities;
mod arrival;
mod exploration;
mod finish;
mod returning;
mod scenery;
mod tempo;

const ENCOUNTER: &str = "incursion.encounter";
const STATUS: &str = "incursion.status";

// One game boundary per transition. The renderer answers independently
// and its counters are process totals. Never hold the lock during a call.
fn trace_pools(link: &mut dyn GameLink, shared: &Shared, index: u32, stage: &str) {
    if link.has("sim.pools") && shared.lock().unwrap().active() {
        let snapshot = link.call("sim.pools", json!({}))
            .unwrap_or_else(|error| json!({"error":error}));
        let render = if link.has("render.stats") && snapshot.get("error").is_none() {
            match link.call("render.stats", json!({})) {
                Ok(mut stats) => stats.get_mut("effects").map(Value::take).unwrap_or_default(),
                Err(error) => json!({"error":error}),
            }
        } else {
            Value::Null
        };
        shared.lock().unwrap().record(json!({"kind":"capacity","stage":stage,
            "index":index,"snapshot":snapshot,"render_effects":render}));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum NativeRole {
    Crew,
    Defender,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
struct NativeIdentity {
    role: NativeRole,
    slot: u8,
    squad: u16,
    actor: u32,
    unit: u32,
    team: u8,
    class_row: u16,
    character: u16,
    opposed_to_player: bool,
}

#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
struct NativeActor {
    #[serde(flatten)]
    id: NativeIdentity,
    position: [f32; 3],
    alive: bool,
}

struct NativeEncounter {
    index: u32,
    site: u32,
    commit: u64,
    generation: u64,
    landings: Vec<[f32; 3]>,
    placement: Option<Vec<NativeActor>>,
    roster: Option<Vec<NativeActor>>,
}

// Alternate full banks only after confirmed retirement of the previous party.
const NATIVE_SLOTS: u32 = pathfind::incursion::MAX_DEFENDERS as u32 + 1;

fn approaching_post(pos: Option<[f32; 3]>, dead: bool, riding: bool, [x, _, _]: [f32; 3]) -> bool {
    let lead = if riding { 44. } else { 12. };
    !dead && pos.is_some_and(|[a, _, _]| a >= x - lead)
}

/// The game refuses a native start within 3 wu of the player and that
/// refusal ends the run. Hold Start while the player stands on or beside
/// any post (with a margin for a tick of motion) and start once they step off.
fn clear_of_posts(pos: Option<[f32; 3]>, posts: &[[f32; 3]]) -> bool {
    const REACH2: f32 = 3.5 * 3.5;
    pos.is_some_and(|[a, b, c]| {
        posts.iter().all(|[x, y, z]| (a - x).powi(2) + (b - y).powi(2) + (c - z).powi(2) > REACH2)
    })
}

#[derive(Debug, Default, PartialEq, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Pacing {
    #[default]
    Hold,
    Pressure,
    Reward,
    Relief,
}

impl Pacing {
    fn choose(self, died: bool, clean: bool, riding: bool, explored: bool) -> Self {
        if died {
            Self::Relief
        } else if clean || explored {
            Self::Reward
        } else if riding && !self.pressure() {
            Self::Pressure
        } else {
            Self::Hold
        }
    }

    fn support(self) -> bool {
        matches!(self, Self::Reward | Self::Relief)
    }

    fn pressure(self) -> bool {
        self == Self::Pressure
    }
}

fn defenders(scale: place::Scale, pacing: Pacing) -> u8 {
    if pacing == Pacing::Relief {
        return 6;
    }
    10 + 2 * u8::from(scale == place::Scale::Wide) + u8::from(pacing.pressure())
}

// The role names are the host's aircraft families. A relief wave uses
// the same transport as a hard wave, with six original defenders signalling
// a slower, lighter manifest. A scenic detour alone never earns a weapon.
fn air_request(request: &mut Value, plan: &Plan, pacing: Pacing, earned: bool) {
    let [span, _, _, _, _, cut, ..] = plan.design.shape.unwrap_or_default();
    let supply = pacing == Pacing::Reward && earned;
    let fighter = pacing == Pacing::Pressure && span < 64;
    request["flyover_role"] = json!(if supply { "support" } else { "pressure" });
    request["flyover_variant"] = json!(if fighter { span } else { span | 128 });
    request["flyover"] = json!(if cut < 128 { -1 } else { 1 });
}

// A 96 or 128 wu island's camp is a second encounter area. Garrison it
// when Studio checked it, the mainland holds at least six defenders and
// the Director is not granting relief.
fn island_camp(place: &Place, plan: &Plan, pacing: Pacing) -> bool {
    plan.design.environment == Some(place::Environment::Island)
        && place.report["checks"]["island_camp"].is_object()
        && plan.squad_size >= 6
        && pacing != Pacing::Relief
}

impl NativeEncounter {
    fn sample(&mut self, status: &Value, epoch: u64) -> Result<(), String> {
        let n = &status["native"];
        if status["mode"] != "native"
            || status["traversal"] != false
            || status["phase"] != "active"
            || n["phase"] != "active"
            || status["epoch"] != epoch
            || status["index"] != self.index
            || (self.index > MAX_INDEX && n["site"] != self.site)
            || n["commit"] != self.commit
            || n["generation"] != self.generation
            || n["mobile"] != false
            || n["area_orders"] != true
            || n["retired"] != false
            || !status["error"].is_null()
            || !n["error"].is_null()
        {
            let reason = status["error"]
                .as_str()
                .or_else(|| n["error"].as_str())
                .or_else(|| status["native_refusal"].as_str())
                .unwrap_or("missing or stale native receipt");
            return Err(format!("Native Incursion unavailable: {reason}"));
        }
        let mut actors: Vec<NativeActor> = serde::Deserialize::deserialize(&n["actors"])
            .map_err(|e| format!("invalid native roster: {e}"))?;
        if actors.len() != self.landings.len() || !(2..=NATIVE_SLOTS as usize).contains(&actors.len())
        {
            return Err("invalid native roster size".into());
        }
        actors.sort_by_key(|a| a.id.slot);
        let crew = actors[0].id;
        let first = NATIVE_SLOTS * ((self.site - 1) % 2);
        let alive = actors.iter().filter(|a| a.alive).count();
        let salted = |id: u32| id >> 16 != 0 && id as u16 != u16::MAX;
        let enemy = agent_proto::hot::incursion_defender_team(crew.team);
        if crew.team >= 8
            || actors.iter().enumerate().any(|(i, a)| {
                let expected = if i == 0 {
                    NativeRole::Crew
                } else {
                    NativeRole::Defender
                };
                let class_row = match i {
                    0 => 1,
                    1 => 2,
                    _ if i == pathfind::incursion::RAMP_START + 3 && a.id.class_row == 4
                        && actors.len() >= 13 && self.landings[1][1].abs() >= 48. => 4,
                    _ if i == pathfind::incursion::LANDING_GUARDS + 1
                        || i == pathfind::incursion::RAMP_START + 1 => 2,
                    _ => 3,
                };
                u32::from(a.id.slot) != first + i as u32
                    || a.id.role != expected
                    || a.id.opposed_to_player != (i != 0)
                    || (i != 0 && a.id.team != enemy)
                    || a.id.class_row != class_row
                    || actors[..i].iter().any(|other| {
                        (a.id.class_row == other.id.class_row)
                            != (a.id.character == other.id.character)
                            || other.id.squad == a.id.squad
                            || other.id.actor as u16 == a.id.actor as u16
                            || other.id.unit as u16 == a.id.unit as u16
                    })
                    || !salted(a.id.actor)
                    || !salted(a.id.unit)
                    || a.id.squad == u16::MAX
                    || a.id.character == u16::MAX
                    || a.id.class_row == u16::MAX
                    || !a.position.iter().all(|v| v.is_finite())
            })
            || n["alive"] != alive
            || status["alive"] != alive
        {
            return Err("invalid native roster or living count".into());
        }
        // A recovered Start can arrive several ticks late. Verify arrival
        // against the frozen host receipt, even on our first observation.
        let mut placement: Vec<NativeActor> = serde::Deserialize::deserialize(&n["placement"])
            .map_err(|e| format!("missing native placement: {e}"))?;
        placement.sort_by_key(|a| a.id.slot);
        if placement.len() != actors.len()
            || self.placement.as_ref().is_some_and(|p| p != &placement)
            || placement.iter().zip(&actors).any(|(a, b)| a.id != b.id)
        {
            return Err("native roster differs from placement receipt".into());
        }
        for (actor, at) in placement.iter().zip(&self.landings) {
            let [x, y, z] = actor.position;
            if !actor.alive
                || !actor.position.iter().all(|v| v.is_finite())
                || (x - at[0]).hypot(y - at[1]).hypot(z - at[2]) > 1.0
            {
                return Err(format!(
                    "unverified native landing for slot {}",
                    actor.id.slot
                ));
            }
        }
        if let Some(previous) = &self.roster
            && previous
                .iter()
                .zip(&actors)
                .any(|(old, new)| old.id != new.id || !old.alive && new.alive)
        {
            return Err("native roster changed identity or revived a member".into());
        }
        self.placement = Some(placement);
        self.roster = Some(actors);
        Ok(())
    }

    fn retire(&self, link: &mut dyn GameLink, epoch: u64) -> Result<Value, String> {
        let (index, commit) = (self.index, self.commit);
        let confirmed = |reply: &Value| {
            reply["epoch"] == epoch
                && reply["index"] == index
                && reply["native"]["commit"] == commit
                && reply["native"]["retired"] == true
        };
        let error = match link.call(
            ENCOUNTER,
            json!({"action":"stop","epoch":epoch,"index":index,"commit":commit}),
        ) {
            Ok(reply) if confirmed(&reply) => return Ok(reply),
            Ok(_) => "missing native retirement receipt".to_string(),
            Err(error) => error,
        };
        // A lost response can follow a completed erase. Recover the full
        // receipt because it can also carry a late encounter failure.
        if let Ok(reply) = link.call(STATUS, json!({"epoch":epoch,"index":index}))
            && confirmed(&reply)
        {
            return Ok(reply);
        }
        Err(format!(
            "native retirement unconfirmed for index {index}, commit {commit}: {error}"
        ))
    }
}

// Single always resolves on the upper deck, even when the network
// proposed the yard. A relay starts inside stores. Only Either can
// begin with a yard objective. Use the network's timing output to
// stagger contact instead of repeating every switchback verbatim.
fn formation(plan: &Plan) -> u8 {
    let yard = plan.sequence == super::gate::Sequence::Either && plan.objective == Zone::Yard;
    let delay = plan.design.shape.map_or(128, |shape| shape[2]);
    let late = match plan.design.approach {
        place::Approach::Split => delay >= 160,
        place::Approach::Switchback => delay >= 96,
    };
    match (late, yard) {
        (false, false) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (true, true) => 3,
    }
}

fn native_intent(
    place: &Place,
    counts: &Value,
    index: u32,
    count: u8,
    layout: u8,
) -> Result<NativeEncounter, String> {
    if !(1..=pathfind::incursion::MAX_DEFENDERS).contains(&usize::from(count)) {
        return Err("native encounter needs one to thirteen defenders".into());
    }
    let corridor = &place.report["checks"]["native_corridor"];
    let walk = &counts["walk"];
    let commit = counts["commit"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("missing native region receipt")?;
    let generation = walk["generation"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("missing native walk generation")?;
    if generation != commit || walk["index"] != index || walk["y"] != place.deck[1] as i32 {
        return Err("wrong native walk binding".into());
    }
    for key in ["surfaces", "sectors"] {
        let refs: [u16; 5] = serde::Deserialize::deserialize(&walk[key])
            .map_err(|_| format!("missing native walk {key}"))?;
        if refs
            .iter()
            .enumerate()
            .any(|(i, r)| *r == u16::MAX || refs[..i].contains(r))
        {
            return Err(format!("invalid native walk {key}"));
        }
    }
    let landing = |key: &str| -> Result<[f32; 3], String> {
        let point = |data: &Value| {
            serde_json::from_value::<[f32; 3]>(data[key].clone())
                .map_err(|_| format!("missing native {key}"))
        };
        let a = point(walk)?;
        let b = point(corridor)?;
        if a.into_iter()
            .zip(b)
            .any(|(x, y)| !x.is_finite() || !y.is_finite() || (x - y).abs() > 0.06)
        {
            return Err(format!("native {key} does not match solved ground"));
        }
        Ok(a)
    };
    // The lower stores floor shares dispatch XY. Both elevations must
    // match the independently solved crossing before any web is cut.
    for key in ["crew", "deck", "below"] {
        landing(key)?;
    }
    // The entire dispatch strip through the control is checked for
    // support and headroom by place::native. Occupy the control first.
    let mut landings = vec![landing("start")?];
    let posts = pathfind::incursion::formation(landing("defender")?, layout)
        .ok_or("invalid native formation")?;
    landings.extend_from_slice(&posts[..usize::from(count)]);
    Ok(NativeEncounter {
        index,
        site: index,
        commit,
        generation,
        landings,
        placement: None,
        roster: None,
    })
}

fn require_traversal(status: &Value) -> Result<(), String> {
    if status["phase"] == "traversal"
        && status["traversal"] == true
        && status["traversal_ready"] != false
    {
        return Ok(());
    }
    let reason = status["error"]
        .as_str()
        .or_else(|| status["phase"].as_str())
        .unwrap_or("host did not confirm traversal");
    Err(format!("Incursion traversal unavailable: {reason}"))
}

// The control is in the centre aisle, behind the window sill. Continue
// the pilot's checked walk to the near dispatch window. The reverse order
// follows the same waypoints back through the aisle and down the ramp.
fn deck_route(place: &Place, traversal: bool) -> Vec<[f32; 3]> {
    let mut route = place.to_deck.clone();
    if !traversal {
        let [x, y, z] = place.deck;
        route.push([x - 3., y - y.signum() * 6., z]);
    }
    route
}

// Historical pilot only. A living patrol must have reached its post and
// have a clear line across the solved static world. This is an opportunity
// to notice the player, not a claim about native perception or facing.
fn pilot_contact(place: &Place, status: &Value, player: [f32; 3]) -> bool {
    status["alive"].as_u64().is_some_and(|n| n > 0)
        && status["enemies"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row["alive"] == true
                    && row["arrived"] == true
                    && serde_json::from_value::<[f32; 3]>(row["position"].clone())
                        .is_ok_and(|pos| clear_view(place, pos, player))
            })
        })
}

fn clear_view(place: &Place, [x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> bool {
    let (dx, dy, dz) = (a - x, b - y, c - z);
    let distance = dx.hypot(dy).hypot(dz);
    if !(6.0..=45.0).contains(&distance) {
        return false;
    }
    let eye = z + 0.6;
    // Clip the eye segment against each convex solid, including thin walls.
    for hull in place.instances.iter().flat_map(|i| &i.hulls) {
        let (mut enter, mut leave) = (0f32, 1f32);
        let blocked = hull.planes.iter().all(|&[nx, ny, nz, d]| {
            let gap = d - (nx * x + ny * y + nz * eye);
            let slope = nx * dx + ny * dy + nz * dz;
            if slope > 0. {
                leave = leave.min(gap / slope);
            } else if slope < 0. {
                enter = enter.max(gap / slope);
            } else {
                return gap >= 0.;
            }
            enter <= leave
        });
        if blocked {
            return false;
        }
    }
    // Half-unit terrain grid. Use the higher corner on each crossed cell.
    let steps = (distance * 4.).ceil() as usize;
    (0..=steps).all(|i| {
        let t = i as f32 / steps as f32;
        let (u, v) = (x + t * dx, y + t * dy);
        let at = [(u / 32.).floor() as i32, (v / 32.).floor() as i32];
        let Some(patch) = place.patches.iter().find(|p| p.at == at) else {
            return false;
        };
        let col = ((u.rem_euclid(32.) * 2.) as usize).min(63);
        let row = ((v.rem_euclid(32.) * 2.) as usize).min(63);
        (row..=row + 1).all(|r| (col..=col + 1).all(|k| patch.z(k, r) < eye + t * dz))
    })
}

struct Prepared {
    place: Place,
    plan: Plan,
    source: &'static str,
    decision: Option<u64>,
}

// A published stretch and its binding outlive the upload. A cache may open
// behind it, advancing the region nonce without changing the new walk.
struct Ahead {
    next: Prepared,
    counts: Value,
    total: Counts,
    spare: Option<Prepared>,
    settled_commit: Option<u64>,
}

// The simpler designs a slot falls back to, most preferred first. With
// the Director (`history` is its committed legs) even a refused proposal
// must leave a returnable site: the ladder starts from the low river route
// with fixed terrain controls and keeps the route rules. The scripted
// canyon has its one default stretch.
fn ladder(index: u32, menu: MenuOptions, history: Option<&[Design]>) -> Vec<Plan> {
    if index > MAX_INDEX {
        return Vec::new();
    }
    match history {
        Some(history) => creative::fallbacks(index, history, menu),
        None => {
            let mut plan = Plan::default();
            menu.apply(index, &mut plan, None);
            vec![plan]
        }
    }
}

fn fallback_row(index: u32, rung: usize, plan: &Plan, stage: &str, error: Option<&str>) -> Value {
    json!({"kind":"fallback","index":index,"rung":rung,"design":plan.design,
        "stage":stage,"error":error})
}

impl Prepared {
    fn fallback(plan: Plan, index: u32) -> Result<Self, String> {
        Ok(Self {
            place: place::build(index, &plan.design)?,
            plan,
            source: "fallback",
            decision: None,
        })
    }

    // The checked continuation: the first rung of the ladder that builds.
    // Each rung that doesn't is logged; only an empty ladder or one that
    // never builds fails.
    fn spare(
        index: u32,
        menu: MenuOptions,
        history: Option<&[Design]>,
        log: &mut Vec<Value>,
    ) -> Result<Option<Self>, String> {
        if index > MAX_INDEX {
            return Ok(None);
        }
        for (rung, plan) in ladder(index, menu, history).into_iter().enumerate() {
            match Self::fallback(plan.clone(), index) {
                Ok(spare) => return Ok(Some(spare)),
                Err(error) => {
                    eprintln!("incursion: destination {index} fallback {rung} not placed: {error}");
                    log.push(fallback_row(index, rung, &plan, "place", Some(&error)));
                }
            }
        }
        Err(format!("destination {index}: no fallback design could be placed"))
    }
}

// The destination is already committed and recorded. Only the outgoing
// portal can change here. Never retry a lost acknowledgement with a spare.
fn open_portal(
    link: &mut dyn GameLink,
    shared: &Shared,
    epoch: u64,
    index: u32,
    webs: &[String],
    counts: &mut Value,
    mut native: Option<&mut NativeEncounter>,
) -> Result<bool, String> {
    use crate::director::expedition::publish::remove_web;

    for id in webs {
        if !shared.lock().unwrap().active() {
            return Ok(false);
        }
        let receipt = remove_web(link, epoch, id)?;
        // Keep the full region totals and walk binding, but advance the
        // tick and nonce together. A stop cannot erase an acknowledged cut.
        counts["at"] = receipt["at"].clone();
        counts["commit"] = receipt["commit"].clone();
        counts["live_instances"] = receipt["live_instances"].clone();
        // The last web can open a native sector link. Keep it with the
        // matching commit, including an empty set while still sealed.
        if let Some(joins) = receipt.get("joins") {
            counts["joins"] = joins.clone();
        }
        let mut state = shared.lock().unwrap();
        state.info["counts"] = counts.clone();
        state.record(json!({"kind":"portal","index":index,"released":id,"counts":receipt}));
        if let Some(owned) = native.as_deref_mut() {
            let commit = counts["commit"]
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("missing native region commit after removing {id}"))?;
            if commit <= owned.commit {
                return Err(format!("stale native region commit after removing {id}"));
            }
            owned.commit = commit;
        }
    }
    Ok(shared.lock().unwrap().active())
}

struct Run {
    scenery: Option<scenery::Grove>,
    carrier_available: bool,
    epoch: u64,
    pacing: Pacing,
    tempo: tempo::Tempo,
    discovery: bool,
    reward_room: bool,
    traversal: bool,
    native: bool,
    // The host can still own the previous squad after self.index advances.
    native_encounter: Option<NativeEncounter>,
    died_since_reveal: bool,
    // A checked placement is not yet a host-owned squad. Keep the final
    // portal receipt until the player reaches the approach.
    awaiting_crew: Option<(NativeEncounter, Value)>,
    revision: u64,
    index: u32,
    place: Place,
    current: Option<Plan>,
    journey_counts: Counts,
    pending: Option<(Prepared, Counts)>,
    ahead: Option<Ahead>,
    visited: Vec<returning::Site>,
    binding: Value,
    latest_commit: u64,
    activated: u64,
    spare: Option<Prepared>,
    encounter: Value,
    watch: Watch,
    director: Option<Director>,
    redirect_zone: Option<Zone>,
    recent: VecDeque<Value>,
    // Fallback rows not yet written to the trace.
    fallback_log: Vec<Value>,
    force: super::Force,
    // The run ends at an extraction after destination 4.
    extraction: Option<finish::Extraction>,
    ledger: finish::Ledger,
}

impl Run {
    fn new(epoch: u64, config: &Config) -> Result<Self, String> {
        let mut fallback_log = Vec::new();
        let spare = Prepared::spare(
            1,
            config.menu,
            config.neural_seed.map(|_| &[][..]),
            &mut fallback_log,
        )?;
        let (place, director) = if let Some(seed) = config.neural_seed {
            let (place, design) = super::creative::opening(seed)?;
            let mut director = Director::new(config.menu);
            director.opening = Some(design);
            (place, Some(director))
        } else {
            (place::canyon()?, None)
        };
        Ok(Self {
            scenery: None,
            carrier_available: config.force.carrier
                || config.neural_seed.is_some_and(|s| s.rotate_right(11) & 3 == 0),
            epoch,
            pacing: Pacing::Hold,
            tempo: tempo::Tempo::default(),
            discovery: false,
            reward_room: false,
            traversal: config.traversal,
            native: config.native,
            native_encounter: None,
            died_since_reveal: false,
            awaiting_crew: None,
            revision: 0,
            index: 0,
            journey_counts: Counts::default().including(&place)?,
            place,
            current: None,
            pending: None,
            ahead: None,
            visited: Vec::new(),
            binding: Value::Null,
            latest_commit: 0,
            activated: 0,
            spare,
            encounter: Value::Null,
            watch: Watch::default(),
            director,
            redirect_zone: None,
            recent: VecDeque::new(),
            fallback_log,
            force: config.force,
            extraction: None,
            ledger: finish::Ledger::default(),
        })
    }

    fn flush_fallbacks(&mut self, shared: &Shared) {
        let rows = std::mem::take(&mut self.fallback_log);
        if rows.is_empty() {
            return;
        }
        let mut state = shared.lock().unwrap();
        for row in rows {
            state.record(row);
        }
    }

    fn live(&self) -> bool {
        self.index > 0 && !self.encounter.is_null() && self.encounter["phase"] != "bypass"
    }

    fn retire(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        previous: Option<u32>,
    ) -> Result<(), String> {
        let stop_error = |error: &String| {
            shared
                .lock()
                .unwrap()
                .record(json!({"kind":"stop_error","error":error}));
        };
        if let Some(owned) = &self.native_encounter {
            let reply = owned.retire(link, self.epoch).inspect_err(stop_error)?;
            let (index, commit) = (owned.index, owned.commit);
            // Cleanup is final even if the host failed while we published.
            // Release this nonce before propagating the encounter failure.
            self.native_encounter = None;
            let native = &reply["native"];
            if reply["phase"] != "stopped"
                || native["phase"] != "stopped"
                || !reply["error"].is_null()
                || !native["error"].is_null()
            {
                let reason = reply["error"]
                    .as_str()
                    .or_else(|| native["error"].as_str())
                    .unwrap_or("unexpected terminal phase");
                let error = format!(
                    "native encounter failed for index {index}, commit {commit}: {reason}"
                );
                shared
                    .lock()
                    .unwrap()
                    .record(json!({"kind":"encounter_error",
                    "index":index,"error":error,"status":reply}));
                return Err(error);
            }
            shared.lock().unwrap().record(json!({"kind":"crew_retired","index":index,
                "commit":commit}));
        } else if !self.native
            && let Some(index) = previous
        {
            link.call(
                ENCOUNTER,
                json!({"action":"stop","epoch":self.epoch,"index":index}),
            )
            .inspect_err(stop_error)?;
        }
        Ok(())
    }

    fn exclude_visit(&self, sample: &Sample) -> bool {
        if !self.live() {
            return false;
        }
        let status = &self.encounter;
        let stale = status["at"]["map_ticks"]
            .as_u64()
            .is_none_or(|t| t.abs_diff(sample.tick) > 30);
        let holding = status["objective_complete"] != true
            && status["progress"].as_f64().is_some_and(|p| p > 0.);
        if stale || holding {
            return true;
        }
        // Progress can reset between reads as a relay advances. Exclude
        // the capture rings even on the exact sample of a handoff.
        let Some([x, y, z]) = sample.pos else {
            return true;
        };
        let controls = [("yard", self.place.yard), ("deck", self.place.deck)];
        controls.into_iter().any(|(name, [a, b, c])| {
            let secured = status["secured"]
                .as_array()
                .is_some_and(|zones| zones.iter().any(|v| v == name));
            (status["objective"] == name || status["sequence"] == "either" || secured)
                && (x - a).hypot(y - b) <= 3.
                && (z - c).abs() <= 1.5
        })
    }

    // Sample before accepting a queued decision. A visit can end while the
    // Director thinks, even when the plan revision hasn't changed.
    fn track(&mut self, sample: &Sample, observe_only: bool) {
        self.died_since_reveal |= sample.dead;
        self.tempo.travel(sample);
        let zone = self.zone(sample, observe_only);
        let forced = self.exclude_visit(sample);
        self.watch.sample(sample, zone, forced);
        if let Some(director) = &mut self.director {
            director.sample(&self.place, &self.watch, sample, forced, &self.encounter);
        }
        let status = &self.encounter;
        self.redirect_zone = match zone {
            "deck" => Some(Zone::Deck),
            "yard" => Some(Zone::Yard),
            _ => None,
        }
        .filter(|_| {
            !self.traversal
                && self.live()
                && self.watch.opportunity().is_some()
                && status["phase"] == "active"
                && status["objective_complete"] == false
                && status["pending_target"].is_null()
                && matches!(
                    (status["target"].as_str(), zone),
                    (Some("yard"), "deck") | (Some("deck"), "yard")
                )
                && sample
                    .pos
                    .is_some_and(|pos| pilot_contact(&self.place, status, pos))
        });
    }

    fn at_exit(&self, [x, y, z]: [f32; 3]) -> bool {
        if self.index != MAX_INDEX {
            return x >= self.place.reveal_x;
        }
        // Reach the court between the pylons. The near edge is the trigger,
        // and the far margin allows for a vehicle crossing between samples.
        let [end, center, floor] = self.place.exit;
        (self.place.reveal_x..=end + 6.).contains(&x)
            && (y - center).abs() <= 11.
            && (z - floor).abs() <= 1.5
    }

    fn zone(&self, sample: &Sample, observe_only: bool) -> &'static str {
        let Some([x, y, z]) = sample.pos else {
            return "unknown";
        };
        if observe_only {
            return "pad";
        }
        if self.at_exit([x, y, z]) {
            return "exit";
        }
        if x < self.place.entry[0] {
            return "approach";
        }
        let near = |p: [f32; 3]| (p[0] - x).hypot(p[1] - y) <= 14. && (z - p[2]).abs() <= 1.5;
        let [dx, dy, dz] = self.place.deck;
        if self.index == 0 && near(self.place.deck) {
            "rim"
        } else if self.index > 0
            && (x - dx).abs() <= 12.
            && (y - dy).abs() <= 7.
            && (z - dz).abs() <= 1.5
        {
            "deck"
        } else if near(self.place.yard) {
            "yard"
        } else if y.abs() > 12. {
            if y > 0. { "north" } else { "south" }
        } else {
            "road"
        }
    }

    fn observe(&mut self, shared: &Shared, config: &Config, sample: &Sample, tx: &SyncSender<()>) {
        let zone = self.zone(sample, config.observe_only);
        let id = self.watch.sequence;
        let tick = sample.tick;
        let can_plan = self.index < MAX_INDEX && self.ahead.is_none() && !self.watch.answered();
        let can_redirect = self.redirect_zone.is_some() && self.watch.opportunity().is_some();
        let pending = self.pending.as_ref().map(|(p, _)| {
            let mut value = json!(p.plan);
            value["decision"] = json!(p.decision);
            value["source"] = json!(p.source);
            value
        });
        let mut obs = json!({
            "run":config.run_id,"epoch":self.epoch,"revision":self.revision,
            "observation":id,"tick":tick,"index":self.index,"observe_only":config.observe_only,
            "mode":config.mode(),"traversal":self.traversal && !self.native,"native":self.native,
            "player":{"position":sample.pos,"in_vehicle":sample.in_vehicle,"dead":sample.dead,"zone":zone},
            "place":if config.observe_only {json!("pad")} else if self.index == 0 {
                self.place.report.get("opening").cloned().unwrap_or_else(||json!("canyon"))
            }
                else {self.place.report["design"].clone()},
            "current":self.current,"encounter":self.encounter,"visit":self.watch.visit(),
            "anchors":(!config.observe_only).then(||json!({
                "entry":self.place.entry,"yard":self.place.yard,"deck_or_rim":self.place.deck,
                "exit":self.place.exit,"forward":"+x","north":"+y"
            })),
            "pending":pending,"can_plan":can_plan,"can_redirect":can_redirect,
            "streamed":self.ahead.as_ref().map(|_| self.index + 1),
            "gate":{"ready":if self.director.is_some() {self.ahead.is_some() || self.index>=MAX_INDEX} else {!self.live() || self.encounter["objective_complete"]==true},
                "terminal":self.index==MAX_INDEX && self.director.is_none(),
                "distance":sample.pos.filter(|_|!config.observe_only).map(|p|(self.place.reveal_x-p[0]).max(0.).round())},
            "events":self.watch.events,"route":self.watch.route,"recent":self.recent,
        });
        // Even the first local fit runs outside the game state lock. Only
        // the next sample can consume the resulting stamped decision.
        let proposal = self.director.as_mut().and_then(|director| {
            obs["signals"] = json!(director.signals());
            obs["history"] = json!(director.history);
            if !can_plan || sample.dead || sample.pos.is_none() {
                return None;
            }
            director.propose(config.neural_seed?, tick)
        });
        let mut state = shared.lock().unwrap();
        if !state.active() {
            return;
        }
        state.phase = if config.observe_only {
            "observing"
        } else {
            "playing"
        };
        state.gate.observe(
            id,
            self.revision,
            tick,
            self.watch.opportunity(),
            can_plan,
            can_redirect,
        );
        state.record(json!({"kind":"obs","obs":obs}));
        if self.director.is_none() && self.watch.due(tick, config.scripted) {
            state.push = Some(obs.clone());
            let _ = tx.try_send(());
        }
        state.observation = obs;
        if let Some((plan, receipt)) = proposal {
            let mut input = json!(plan);
            input["action"] = json!("plan");
            input["reason"] = json!("Local traversal proposal from the observed route");
            for field in ["run", "epoch", "revision", "observation"] {
                input[field] = state.observation[field].clone();
            }
            let queued = state.act("neural", input);
            if queued.is_err() {
                self.director.as_mut().unwrap().applied(false);
            }
            state.record(json!({"kind":"proposal","observation":id,"policy":receipt,
                "decision":queued.as_ref().ok().map(|q| &q["decision"]),"error":queued.as_ref().err()}));
        }
    }

    fn act(
        &mut self,
        link: &mut dyn GameLink,
        decision: &Decision,
        tick: u64,
    ) -> Result<Value, String> {
        decision.fresh(self.revision, tick)?;
        if decision.visit.is_some() && decision.visit != self.watch.opportunity() {
            return Err("visit ended or already answered".into());
        }
        match &decision.request.action {
            Action::Plan(plan) => {
                if self.watch.answered() {
                    return Err("visit already answered".into());
                }
                let (place, total) =
                    self.journey_counts
                        .checked(&self.place, self.index + 1, plan)?;
                // Keep the last good plan on every failure.
                let prepared = Prepared {
                    place,
                    plan: plan.clone(),
                    source: decision.source,
                    decision: Some(decision.id),
                };
                let supersedes = self
                    .pending
                    .replace((prepared, total))
                    .and_then(|(p, _)| p.decision);
                self.revision += 1;
                Ok(json!({"action":"plan","supersedes":supersedes,"destination":self.index+1}))
            }
            Action::Redirect { target } => {
                if decision.visit.is_none() || self.redirect_zone != Some(*target) {
                    return Err("no longer a local patrol opportunity".into());
                }
                self.encounter = link.call(
                    ENCOUNTER,
                    json!({"action":"redirect","epoch":self.epoch,
                    "index":self.index,"target":target}),
                )?;
                if self.encounter["pending_target"] != json!(target) {
                    return Err("host did not confirm the patrol warning".into());
                }
                self.revision += 1;
                self.watch.event(tick, "redirect_warned");
                Ok(json!({"action":"redirect","target":target,
                    "pending_target":self.encounter["pending_target"]}))
            }
            Action::Wait {} => Ok(json!({"action":"wait"})),
        }
    }

    fn accept(&mut self, link: &mut dyn GameLink, shared: &Shared, tick: u64) {
        let decision = shared.lock().unwrap().gate.queued.take();
        if let Some(d) = decision {
            let outcome = self.act(link, &d, tick);
            if d.source == "neural"
                && let Some(director) = &mut self.director
            {
                director.applied(outcome.is_ok());
            }
            if d.visit.is_some() && outcome.is_ok() {
                self.watch.respond(match &d.request.action {
                    Action::Plan(_) => "plan",
                    Action::Redirect { .. } => "redirect",
                    Action::Wait {} => "wait",
                });
            }
            let row = json!({"kind":"apply","tick":tick,"decision":d.id,"source":d.source,
                "reason":d.request.reason,"visit":d.visit,
                "observation":d.request.observation,"obs_tick":d.obs_tick,"revision":self.revision,
                "result":outcome.as_ref().ok(),"error":outcome.as_ref().err()});
            shared.lock().unwrap().record(row.clone());
            remember(&mut self.recent, 4, row);
        }
    }

    fn update(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        tick: u64,
    ) -> Result<(), String> {
        if !self.live() {
            return Ok(());
        }
        let status = link.call(STATUS, json!({"epoch":self.epoch,"index":self.index}))?;
        if let Some(site) = self.place.report["index"].as_u64() {
            self.ledger.encounter(site as u32, &self.encounter, &status);
        }
        if let Some(owned) = &mut self.native_encounter {
            owned.sample(&status, self.epoch)?;
        } else if self.traversal {
            require_traversal(&status)?;
        }
        if matches!(
            status["phase"].as_str(),
            Some("failed" | "inactive" | "stopped")
        ) {
            // A host that cannot maintain this encounter must not silently
            // grant the objective. Preserve an explicit, unrewarded bypass.
            // The host ticker already retires failed patrols.
            let earned = status["objective_complete"] == true
                || self.encounter["objective_complete"] == true;
            shared
                .lock()
                .unwrap()
                .record(json!({"kind":"encounter_error","tick":tick,
                "index":self.index,"status":status}));
            self.watch.event(tick, "encounter_unavailable");
            if status["objective"].is_string() && status["secured"].is_array() {
                self.encounter = status.clone();
            }
            self.encounter["phase"] = json!("bypass");
            self.encounter["error"] = status["error"].clone();
            self.encounter["host_phase"] = status["phase"].clone();
            self.encounter["objective_complete"] = json!(earned);
            self.encounter["pending_target"] = Value::Null;
            self.encounter["alive"] = json!(0);
            self.encounter["enemies"] = json!([]);
            return Ok(());
        }
        if status["secured"].as_array().map_or(0, Vec::len)
            > self.encounter["secured"].as_array().map_or(0, Vec::len)
        {
            self.watch.event(tick, "control_secured");
        }
        if !self.encounter["pending_target"].is_null() && status["pending_target"].is_null() {
            self.watch.event(
                tick,
                if status["target"] == self.encounter["pending_target"] {
                    "squad_redirected"
                } else {
                    "redirect_cancelled"
                },
            );
        }
        if status["objective_complete"] == true && self.encounter["objective_complete"] != true {
            self.watch.event(tick, "objective_complete");
            if self.native {
                trace_pools(link, shared, self.index, "objective");
            }
        }
        if status["alive"] != self.encounter["alive"] {
            self.watch.event(tick, "squad_changed");
        }
        if status["phase"] != self.encounter["phase"] {
            self.watch.event(tick, "encounter_changed");
        }
        self.encounter = status;
        Ok(())
    }

    fn publish_ahead(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        sample: &Sample,
        early: bool,
    ) -> Result<(), String> {
        let tick = sample.tick;
        let index = self.index + 1;
        // The last eligible decision has already been applied. Close this
        // revision before any upload, including a slow or paused handover.
        {
            let mut state = shared.lock().unwrap();
            if !state.active() {
                return Ok(());
            }
            state.observation = Value::Null;
            state.push = None;
            if let Some(d) = state.gate.retire(self.revision + 1) {
                state.record(json!({"kind":"cancel","source":d.source,"decision":d.id,
                    "tick":tick,"reason":"destination locked for publication"}));
            }
        }
        let menu = self.director.as_ref().map(|d| d.menu).unwrap_or_default();
        let history = self.director.as_ref().map(|d| d.history.clone());
        let publish_next = |game: &mut dyn GameLink, next: &Prepared| {
            crate::director::expedition::publish::publish_destination(
                game,
                self.epoch,
                &next.place.patches,
                &next.place.instances,
                &self.place.gate,
                self.native
                    .then_some((index, next.place.deck[1], &next.place.report)),
                || shared.lock().unwrap().active(),
            )
        };
        let backup = self.spare.take().ok_or("no checked continuation")?;
        if !shared.lock().unwrap().active() {
            return Ok(());
        }
        // Try the proposal, then the checked reserve, then rebuild this slot
        // from each simpler rung left on its ladder. Log every fallback;
        // stop only when the last rung fails too.
        let rungs = ladder(index, menu, history.as_deref());
        let reserve_rung = rungs.iter().position(|plan| *plan == backup.plan);
        let mut rung = reserve_rung;
        let mut next_rung = reserve_rung.map_or(0, |r| r + 1);
        let mut proposal = self.pending.take();
        let mut reserve = Some(backup);
        let mut failures = 0;
        let mut rungs_failed = 0;
        let fail = |rung: Option<usize>, plan: &Plan, stage: &str, error: &str| {
            eprintln!(
                "incursion: destination {index} fallback {rung:?} failed to {stage}: {error}"
            );
            shared.lock().unwrap().record(
                json!({"kind":"fallback","tick":tick,"index":index,"rung":rung,
                "design":plan.design,"stage":stage,"error":error}),
            );
        };
        let (next, counts, total) = loop {
            let (candidate, total) = if let Some(checked) = proposal.take() {
                checked
            } else {
                let built = if let Some(spare) = reserve.take() {
                    Ok(spare)
                } else if let Some(plan) = rungs.get(next_rung) {
                    rung = Some(next_rung);
                    next_rung += 1;
                    Prepared::fallback(plan.clone(), index).map_err(|e| (plan.clone(), e))
                } else {
                    return Err(format!(
                        "destination {index}: {rungs_failed} fallbacks all failed"
                    ));
                };
                let checked = built.and_then(|f| {
                    match place::seam(&self.place, &f.place)
                        .and_then(|()| self.journey_counts.including(&f.place))
                    {
                        Ok(total) => Ok((f, total)),
                        Err(e) => Err((f.plan, e)),
                    }
                });
                match checked {
                    Ok(checked) => checked,
                    Err((plan, error)) => {
                        failures += 1;
                        rungs_failed += 1;
                        fail(rung, &plan, "place", &error);
                        continue;
                    }
                }
            };
            match publish_next(link, &candidate) {
                Ok(Some(counts)) => {
                    if candidate.decision.is_none() && failures > 0 {
                        shared.lock().unwrap().record(
                            json!({"kind":"fallback","tick":tick,"index":index,"rung":rung,
                            "design":candidate.plan.design,"stage":"published","after":failures}),
                        );
                    }
                    break (candidate, counts, total);
                }
                Ok(None) => return Ok(()),
                Err(error) => {
                    if !shared.lock().unwrap().active() {
                        return Ok(());
                    }
                    // A lost acknowledgement is not proof of rejection.
                    // Never replace terrain that might already be visible.
                    let ground = link.call("world.patches", json!({}))?;
                    let rows = ground["patches"].as_array().ok_or("missing patch list")?;
                    if rows.iter().any(|p| {
                        candidate
                            .place
                            .patches
                            .iter()
                            .any(|q| p["at"] == json!(q.at))
                    }) {
                        return Err(format!("cannot confirm region commit: {error}"));
                    }
                    failures += 1;
                    if candidate.decision.is_some() {
                        shared
                            .lock()
                            .unwrap()
                            .record(json!({"kind":"publish_error","tick":tick,
                            "decision":candidate.decision,"error":error}));
                    } else {
                        rungs_failed += 1;
                        fail(rung, &candidate.plan, "publish", &error);
                    }
                }
            }
        };
        // Reserve another checked continuation BEFORE opening this exit,
        // after the stretch it follows.
        let history = history.map(|mut legs| {
            legs.push(next.plan.design);
            legs
        });
        let mut log = Vec::new();
        let spare = Prepared::spare(index + 1, menu, history.as_deref(), &mut log);
        {
            let mut state = shared.lock().unwrap();
            for row in log {
                state.record(row);
            }
        }
        let spare = spare?;
        self.ahead = Some(Ahead {
            next,
            counts,
            total,
            spare,
            settled_commit: None,
        });
        if early {
            let ahead = self.ahead.as_mut().unwrap();
            let mut receipt = ahead.counts.clone();
            {
                let mut state = shared.lock().unwrap();
                state.info["streamed"] = json!(index);
                state.info["journey_counts"] = json!(total);
                state.record(
                    json!({"kind":"stream","index":index,"tick":tick,"player":sample.pos,
                    "active":self.index,"counts":receipt,"design":ahead.next.plan.design}),
                );
            }
            // Validate the original walk before any edits. The eventual
            // squad size is still free to respond to the ongoing fight.
            let mut binding = self
                .native
                .then(|| {
                    native_intent(
                        &ahead.next.place,
                        &receipt,
                        index,
                        1,
                        formation(&ahead.next.plan),
                    )
                })
                .transpose()?;
            if !driver::after_publish(link, self.epoch, &receipt, || {
                shared.lock().unwrap().active()
            })? || !open_portal(
                link,
                shared,
                self.epoch,
                index,
                &self.place.webs,
                &mut receipt,
                binding.as_mut(),
            )? {
                return Ok(());
            }
            ahead.settled_commit = Some(receipt["commit"].as_u64().ok_or("missing stream commit")?);
        }
        Ok(())
    }

    fn reveal(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        sample: &Sample,
    ) -> Result<(), String> {
        let tick = sample.tick;
        let index = self.index + 1;
        if self.ahead.is_none() {
            self.publish_ahead(link, shared, sample, false)?;
        }
        let Some(Ahead {
            next,
            counts,
            total,
            spare,
            settled_commit,
        }) = self.ahead.take()
        else {
            return Ok(());
        };
        let retiring = self.live().then_some(self.index);
        let why = if self.index == 0 {
            "canyon_exit"
        } else if self.encounter["objective_complete"] == true {
            "earned_exit"
        } else {
            "bypass_exit"
        };
        self.encounter = Value::Null;
        let Prepared {
            place,
            mut plan,
            decision,
            source,
        } = next;
        let signals = self.director.as_ref().map(Director::signals).unwrap_or_default();
        let clean = why == "earned_exit" && self.native_encounter.as_ref()
            .and_then(|e| e.roster.as_deref())
            .is_some_and(tempo::clean_win);
        let died = std::mem::take(&mut self.died_since_reveal);
        let earned = clean || self.tempo.response == Pacing::Reward;
        let island_visit = self.tempo.landed();
        if self.native {
            self.pacing = self.tempo.next(self.pacing, died, clean, sample.in_vehicle,
                signals[2] >= 0.6 && why != "bypass_exit");
            self.tempo = tempo::Tempo::for_walk(&counts["walk"]);
            plan.squad_size = defenders(plan.design.scale, self.pacing);
            self.reward_room = place.side_room.is_some()
                && place.report["side_room"]["release_attempted"] != true
                && place.report["side_room"]["open"] != true;
            self.discovery =
                clean || self.pacing.support() || (why == "canyon_exit" && !sample.in_vehicle);
        }
        let activity = if self.native && plan.design.environment.is_some() {
            self.director.as_ref().and_then(|d| {
                let familiar = d.history.iter().any(|old| old.environment == plan.design.environment);
                let investigating = signals[2] >= 0.6 || signals[5] >= 0.5;
                activities::select(d.menu, index, &mut plan, self.pacing, familiar, investigating)
            })
        } else {
            None
        };
        let pacing = self.pacing;
        let layout = formation(&plan);
        self.revision += 1;
        self.index = index;
        self.activated = tick;
        let site = place.report["index"].as_u64().ok_or("missing site")? as u32;
        self.ledger.visit(site);
        let returning = index > MAX_INDEX;
        self.journey_counts = total;
        self.watch.interrupt();
        if let Some(director) = &mut self.director {
            // Only the acknowledged publication enters model history. This
            // includes the actual spare if the proposed upload was refused.
            if returning {
                director.begin_visit(&plan);
            } else {
                director.commit(&plan);
            }
        }
        {
            let mut state = shared.lock().unwrap();
            state.record(
                json!({"kind":if returning {"revisit"} else {"reveal"},"tick":tick,"index":index,"site":site,"source":source,
                "decision":decision,"revision":self.revision,"plan":plan,"why":why,"activity":activity,
                "pacing":pacing,"formation":self.native.then_some(layout),"signals":signals,"clean":clean,"died":died,"island_visit":island_visit,"reward_room":self.reward_room,"discovery":self.discovery,
                "released":self.place.gate,"counts":counts,"journey_counts":total,
                "geometry":place.report.clone()}),
            );
            state.info["pacing"] = json!(pacing);
            state.info["response"] = json!(self.tempo.response);
            state.info["previous_geometry"] = self.place.report.clone();
            state.info["site"] = json!(site);
            state.info["activity"] = json!(activity);
            state.info["geometry"] = place.report.clone();
            state.info["index"] = json!(index);
            state.info["revision"] = json!(self.revision);
            state.info["current"] = json!(plan);
            state.info["streamed"] = Value::Null;
            state.info["committed_by"] = json!(source);
            state.info["committed_decision"] = json!(decision);
            if settled_commit.is_none() {
                state.info["counts"] = counts.clone();
            } else if returning {
                // A visit changes the binding, but adds no ground. Preserve
                // the latest edit nonce, tick and live totals.
                state.info["counts"]["walk"] = counts["walk"].clone();
            }
            state.info["journey_counts"] = json!(total);
            if let Some(director) = &self.director {
                state.info["history"] = json!(director.history);
            }
        }
        let mut counts = counts;
        let webs = std::mem::take(&mut self.place.webs);
        let previous = std::mem::replace(&mut self.place, place);
        let fortress_exit = previous.report["design"]["exit"] == "tunnel";
        if let Some(old) = self.current.replace(plan.clone())
            && self.native
            && self.director.is_some()
        {
            self.visited.push(returning::Site {
                place: previous,
                plan: old,
                receipt: self.binding.take(),
            });
        }
        self.binding = counts.clone();
        self.spare = spare;
        let mut native = self
            .native
            .then(|| native_intent(&self.place, &counts, site, plan.squad_size, layout))
            .transpose()?;
        // The previous encounter still belongs to this run, even on Stop
        // or a failed frame wait. Never send its cleanup to the new index.
        let settled = if let Some(commit) = settled_commit {
            if let Some(owned) = native.as_mut() {
                owned.commit = commit;
            }
            Ok(true)
        } else { driver::after_publish(link, self.epoch, &counts, || {
            shared.lock().unwrap().active()
        })
        .and_then(|ready| {
            if !ready {
                return Ok(false);
            }
            open_portal(
                link,
                shared,
                self.epoch,
                index,
                &webs,
                &mut counts,
                native.as_mut(),
            )
        }) };
        self.retire(link, shared, retiring)?;
        if !settled? || !shared.lock().unwrap().active() {
            return Ok(());
        }
        if let Some(owned) = native.as_mut() {
            owned.index = index;
            self.latest_commit = owned.commit;
        }
        let opened = counts["at"]["map_ticks"]
            .as_u64()
            .ok_or("region receipt has no map tick")?;
        self.watch.event(
            opened.max(tick),
            if returning {
                "return_challenge"
            } else {
                "destination_open"
            },
        );
        if !returning {
            self.plant(shared);
        }
        // Traversal still checks the walking path and plays the full objective.
        // Only the historical opposing-bot pilot needs arrival positions.
        let arrivals = if self.traversal {
            &[][..]
        } else {
            self.place.arrivals.as_slice()
        };
        let mut request = json!({"action":"start","epoch":self.epoch,"index":index,
            "yard":self.place.yard,"deck":self.place.deck,"exit":self.place.exit,
            "arrivals":arrivals,"to_deck":deck_route(&self.place, self.traversal),"squad_size":plan.squad_size,
            "target":plan.target,"objective":plan.objective,"sequence":plan.sequence,
            "traversal":self.traversal});
        if let Some(owned) = native {
            if let Some(name) = activity {
                request["activity"] = json!(name);
            }
            if self.director.is_some() && plan.design.environment.is_some() {
                air_request(&mut request, &plan, pacing, earned);
            } else {
                request["flyover_role"] = json!("none");
            }
            request["native"] = json!({"commit":owned.commit,"generation":owned.generation,
                "start":owned.landings[0],"deck":owned.landings[1],"formation":layout});
            // Use the main drive already swept on both wheel tracks. Leave
            // the portal and its bridge open. Light sites keep foot traffic.
            if plan.squad_size >= 10 && plan.design.environment.is_some()
                && pacing != Pacing::Relief && !returning
            {
                request["convoy"] = json!(self.place.waypoints[18..=46].iter().rev().collect::<Vec<_>>());
                request["outpost"] = scenery::outpost(&self.place);
                // One opportunity per selected run. The capital ship needs
                // the open sky over the coast. Never displace a reward or fighter,
                // unless forced: then the first island visit the host accepts
                // (coastal deck and outpost) takes it with a pressure transport.
                let forced = self.force.carrier
                    && plan.design.environment == Some(place::Environment::Island)
                    && self.place.deck[1].abs() == 56.
                    && !request["outpost"].is_null();
                if self.carrier_available
                    && plan.design.environment.is_some_and(place::Environment::is_coast)
                    && (forced
                        || fortress_exit
                            && request["flyover_role"] == "pressure"
                            && request["flyover_variant"].as_u64().is_some_and(|v| v >= 128))
                {
                    if forced {
                        let variant = request["flyover_variant"].as_u64().unwrap_or(0);
                        request["flyover_role"] = json!("pressure");
                        request["flyover_variant"] = json!(variant | 128);
                    }
                    request["carrier"] = json!(true);
                    self.carrier_available = false;
                }
            }
            if returning {
                request["native"]["site"] = json!(site);
            }
            let checks = &self.place.report["checks"];
            if plan.sequence == super::gate::Sequence::Relay {
                request["intel"] = json!(self.place.stores_point());
                request["guide_walk"] = checks["intel_route"].clone();
            } else if plan.sequence == super::gate::Sequence::Single
                && checks["dispatch_walk"].is_array()
            {
                request["guide_walk"] = checks["dispatch_walk"].clone();
            }
            if self.reward_room {
                request["reward_room"] = json!(true);
            }
            if island_camp(&self.place, &plan, pacing) {
                request["island_camp"] = json!(true);
            }
            self.awaiting_crew = Some((owned, request));
            self.encounter = json!({"phase":"approach","index":index,
                "objective":plan.objective,"sequence":plan.sequence,"objective_complete":false});
            return Ok(());
        }
        self.start_encounter(link, shared, tick, opened, request)
    }

    fn approach(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        sample: &Sample,
        revisit: Option<returning::Approach>,
    ) -> Result<(), String> {
        let Some((owned, request)) = &self.awaiting_crew else { return Ok(()) };
        // Stage both groups as the player enters the destination, before
        // either fork reaches the foot of the ramp. No lateral penalty.
        let emerging = request["carrier"] == true && !sample.dead && sample.pos.is_some();
        let ready = if owned.index > MAX_INDEX {
            returning::ready(&self.place, owned, sample, revisit)
        } else {
            emerging || approaching_post(sample.pos, sample.dead, sample.in_vehicle, owned.landings[0])
        };
        if !ready || !clear_of_posts(sample.pos, &owned.landings) {
            return Ok(());
        }
        let (owned, request) = self.awaiting_crew.take().unwrap();
        self.native_encounter = Some(owned);
        let started = self.start_encounter(link, shared, sample.tick, sample.tick, request);
        trace_pools(link, shared, self.index, if started.is_ok() { "crew" } else { "crew_error" });
        started?;
        if self.native_encounter.is_some() {
            self.watch.event(sample.tick, "crew_activated");
            shared.lock().unwrap().record(json!({"kind":"crew_activated","index":self.index,
                "tick":sample.tick,"player":sample.pos,"native":self.encounter["native"]}));
        }
        Ok(())
    }

    fn start_encounter(&mut self, link: &mut dyn GameLink, shared: &Shared, tick: u64, opened: u64, request: Value) -> Result<(), String> {
        let index = self.index;
        if !shared.lock().unwrap().active() {
            self.native_encounter = None;
            return Ok(());
        }
        let result = link.call(ENCOUNTER, request);
        self.encounter = match result {
            Ok(status) => status,
            Err(error) => {
                // Recover a lost acknowledgement. Only the historical pilot
                // permits a bypass after a confirmed rejection.
                let status = link.call(STATUS, json!({"epoch":self.epoch,"index":index}))?;
                if status["phase"] == "inactive" {
                    if self.traversal {
                        self.native_encounter = None;
                        let mode = if self.native { "native" } else { "traversal" };
                        return Err(format!("Incursion {mode} {index} refused: {error}"));
                    }
                    shared
                        .lock()
                        .unwrap()
                        .record(json!({"kind":"encounter_error","tick":tick,
                        "index":index,"error":error}));
                    self.watch.event(
                        status["at"]["map_ticks"].as_u64().unwrap_or(opened),
                        "encounter_unavailable",
                    );
                    let plan = self.current.as_ref().ok_or("missing encounter plan")?;
                    json!({"phase":"bypass","error":error,"objective_complete":false,
                        "objective":plan.objective,"sequence":plan.sequence,"secured":[],
                        "pending_target":null,"traversal":self.traversal})
                } else {
                    status
                }
            }
        };
        if let Some(owned) = &mut self.native_encounter {
            owned.sample(&self.encounter, self.epoch)?;
        } else if self.traversal {
            require_traversal(&self.encounter)?;
        }
        Ok(())
    }
}

pub(super) fn drive(
    link: &mut dyn GameLink,
    shared: &Shared,
    config: &Config,
    tx: SyncSender<()>,
    scenery_endpoint: Option<&crate::director::obs::Game>,
) -> Result<(), String> {
    if config.neural_seed.is_some() && (!config.traversal || config.observe_only || config.scripted)
    {
        return Err("The neural Director requires traversal only".into());
    }
    let epoch = driver::epoch(link)?;
    if !config.observe_only {
        if !link.has(ENCOUNTER) || !link.has(STATUS) {
            return Err("paired game does not support Incursion encounters".into());
        }
        let host = link.call(STATUS, json!({"epoch":epoch,"index":1}))?;
        if host["ready"] != true || host["phase"] != "inactive" {
            return Err(host["refusal"]
                .as_str()
                .unwrap_or("Start a fresh private Incursion host")
                .into());
        }
        if config.native && host["native_ready"] != true {
            return Err(host["native_refusal"]
                .as_str()
                .unwrap_or("Host lacks native Incursion support")
                .into());
        }
        if config.traversal && host["traversal_ready"] != true {
            return Err(
                "Traversal needs a compatible private Incursion host with zero Clankers".into(),
            );
        }
        for (method, key) in [
            ("world.patches", "patches"),
            ("world.instances", "instances"),
        ] {
            if !link.call(method, json!({}))?[key]
                .as_array()
                .is_some_and(Vec::is_empty)
            {
                return Err("Start a fresh Incursion map before building the canyon".into());
            }
        }
    }
    let mut run = Run::new(epoch, config)?;
    run.flush_fallbacks(shared);
    let first = driver::sample(link, epoch, None)?;
    if !config.observe_only
        && (first.dead
            || !first.pos.is_some_and(|[x, y, z]| {
                x.abs() <= 6.5 && y.abs() <= 6.5 && (-1.0..4.0).contains(&z)
            }))
    {
        return Err("Start Incursion with the player alive on the pad".into());
    }
    // Launch Rush alongside the first staged upload so a cold session has
    // the whole approach to answer. No game waits behind the model.
    run.track(&first, config.observe_only);
    run.observe(shared, config, &first, &tx);
    if !config.observe_only && shared.lock().unwrap().active() {
        let Some(counts) = publish_while(
            link,
            epoch,
            &run.place.patches,
            &run.place.instances,
            &[],
            &[],
            || shared.lock().unwrap().active(),
        )?
        else {
            return Ok(());
        };
        {
            let mut state = shared.lock().unwrap();
            state.info["geometry"] = run.place.report.clone();
            state.info["counts"] = counts.clone();
            state.info["journey_counts"] = json!(run.journey_counts);
            state.record(json!({"kind":"canyon","tick":first.tick,"epoch":epoch,
                "opening":run.place.report["opening"],"design":run.place.report["design"],
                "geometry":run.place.report.clone()}));
            if !state.active() {
                return Ok(());
            }
        }
        if !driver::after_publish(link, epoch, &counts, || shared.lock().unwrap().active())? {
            return Ok(());
        }
        let delivery = config.neural_seed.map(|s| config.force.arrival(s));
        driver::start_seeded(link, epoch, delivery)?;
        if let Some(seed) = config.neural_seed {
            // The pause screen and the summary show the seed. Optional.
            let shown = if link.has("incursion.run") {
                link.call("incursion.run", json!({"epoch":epoch,"seed":seed}))
            } else {
                Err("missing incursion.run".into())
            };
            if let Err(error) = shown {
                shared.lock().unwrap().record(json!({"kind":"seed_error","error":error}));
            }
        }
        if let (Some(seed), Some(delivery), Some(endpoint)) = (config.neural_seed, delivery, scenery_endpoint) {
            arrival::supply(endpoint, shared, &run.place, epoch, seed, delivery);
        }
        if let Some(endpoint) = scenery_endpoint {
            run.scenery = scenery::Grove::connect(endpoint, shared);
            run.plant(shared);
        }
        if run.native {
            trace_pools(link, shared, 0, "opening");
        }
    }
    let result = run.play(link, shared, config, &tx, first.tick);
    // Retry an unconfirmed handover even if the new region has no encounter.
    let previous = run.live().then_some(run.index);
    let retired = run.retire(link, shared, previous);
    if let (Some(grove), Some(endpoint)) = (run.scenery, scenery_endpoint) {
        grove.clear(shared, epoch, endpoint);
    }
    if let Err(error) = retired {
        return Err(match result {
            Err(cause) if cause != error => format!("{cause}. Cleanup failed: {error}"),
            Err(cause) => cause,
            Ok(()) => error,
        });
    }
    result
}

impl Run {
    fn play(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        config: &Config,
        tx: &SyncSender<()>,
        mut tick: u64,
    ) -> Result<(), String> {
        let mut respawn = false;
        let mut beach = None;
        let mut checkpoint = [-4.5, 0., 1.];
        while shared.lock().unwrap().active() {
            let Some((mut sample, vitality)) = driver::next_live(link, self.epoch, tick)? else {
                self.watch.interrupt();
                self.tempo.interrupt();
                if let Some(director) = &mut self.director {
                    director.interrupt();
                }
                continue;
            };
            if !shared.lock().unwrap().active() {
                break;
            }
            tick = sample.tick;
            if !config.observe_only {
                if respawn && !sample.dead && sample.pos.is_some() {
                    let sheltered = match beach.take() {
                        Some(center) => driver::recover_beach(link, self.epoch, center)?,
                        None => false,
                    };
                    if sheltered {
                        self.watch.event(tick, "recovered_on_beach");
                    } else if !driver::restore(link, self.epoch, checkpoint)? {
                        self.watch.event(tick, "recovered_on_foot");
                    }
                    respawn = false;
                    continue;
                }
                if sample.dead && !respawn {
                    beach = self.tempo.beach_return(tick);
                    respawn = true;
                }
                if self.index > 0 && sample.pos.is_some_and(|p| p[0] >= self.place.entry[0]) {
                    checkpoint = self.place.entry;
                }
                if self.awaiting_crew.is_none() {
                    self.update(link, shared, tick)?;
                }
                self.adapt(shared, &sample, vitality);
                if self.awaiting_crew.is_some() {
                    self.approach(link, shared, &sample, None)?;
                } else {
                    if let Err(error) = self.explore(link, shared, &sample) {
                        // A refused optional cache cannot close the main exit.
                        shared.lock().unwrap().record(json!({
                            "kind":"side_room_error","index":self.index,"tick":tick,"error":error,
                        }));
                    }
                }
                if self.finish(link, shared, config.neural_seed, &sample)? {
                    self.watch.event(tick, "route_complete");
                    self.observe(shared, config, &sample, tx);
                    break;
                }
            }
            self.track(&sample, config.observe_only);
            self.accept(link, shared, tick);
            let at_exit = !sample.dead && sample.pos.is_some_and(|p| self.at_exit(p));
            let earned = !self.live() || self.encounter["objective_complete"] == true;
            let rolling = self.director.is_some();
            if rolling
                && self.index < MAX_INDEX
                && self.ahead.is_none()
                && self.awaiting_crew.is_none()
                && !sample.dead
                && !at_exit
                && sample.pos.is_some_and(|p| {
                    p[0] >= self.place.exit[0] - if sample.in_vehicle { 132. } else { 104. }
                })
            {
                self.publish_ahead(link, shared, &sample, true)?;
                // A fresh sample can still belong to this same encounter,
                // even if the driver doubled back during publication.
                continue;
            }
            let revisit = config
                .neural_seed
                .and_then(|seed| self.revisit(seed, &sample));
            if !config.observe_only
                && (revisit.is_some()
                    || at_exit
                        && (if rolling {
                            self.index < MAX_INDEX
                        } else {
                            earned
                        }))
            {
                if !rolling && self.index == MAX_INDEX {
                    if self.native {
                        self.retire(link, shared, None)?;
                    }
                    self.watch.event(tick, "route_complete");
                    self.observe(shared, config, &sample, tx);
                    break;
                }
                // Preserve any last-second turn or dismount on the old
                // approach, but never push that position with the new
                // encounter. Publication can take several game seconds.
                self.reveal(link, shared, &sample)?;
                if !shared.lock().unwrap().active() {
                    break;
                }
                // The reveal is already committed. A pause resumes the
                // ordinary loop at the new index, without replaying it.
                let Some((fresh, vitality)) = driver::next_live(link, self.epoch, tick)? else {
                    continue;
                };
                sample = fresh;
                tick = sample.tick;
                self.adapt(shared, &sample, vitality);
                self.approach(link, shared, &sample, revisit)?;
                self.track(&sample, false);
                respawn |= sample.dead;
                if sample.pos.is_some_and(|p| p[0] >= self.place.entry[0]) {
                    checkpoint = self.place.entry;
                }
            }
            self.observe(shared, config, &sample, tx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_waits_while_the_player_stands_on_a_post() {
        let posts = [[10., 0., 0.], [20., 4., 0.]];
        assert!(!clear_of_posts(Some([20., 5., 0.5]), &posts));
        assert!(!clear_of_posts(None, &posts));
        assert!(clear_of_posts(Some([15., 0., 0.]), &posts));
    }

    #[test]
    fn only_earned_support_replaces_the_transport() {
        let mut plan = Plan::default();
        plan.design.shape = Some([0; 8]);
        let mut request = json!({});
        for pace in [Pacing::Hold, Pacing::Reward, Pacing::Relief] {
            air_request(&mut request, &plan, pace, false);
            assert_eq!(request["flyover_role"], "pressure");
            assert_eq!(request["flyover_variant"], 128);
        }
        air_request(&mut request, &plan, Pacing::Reward, true);
        assert_eq!(request["flyover_role"], "support");
        air_request(&mut request, &plan, Pacing::Pressure, false);
        assert_eq!(request["flyover_variant"], 0);
        plan.design.shape = Some([172; 8]);
        air_request(&mut request, &plan, Pacing::Pressure, false);
        assert_eq!(request["flyover_variant"], 172);
        assert_eq!(request["flyover"], 1);
    }

    #[test]
    fn each_approach_changes_its_screen_for_a_yard_objective() {
        use super::super::gate::Sequence;
        for approach in [place::Approach::Split, place::Approach::Switchback] {
            let mut plan = Plan::default();
            plan.design.approach = approach;
            plan.sequence = Sequence::Either;
            plan.objective = Zone::Deck;
            let deck = formation(&plan);
            plan.objective = Zone::Yard;
            let yard = formation(&plan);
            assert_ne!(deck, yard);
            assert!(deck < pathfind::incursion::FORMATIONS);
            assert!(yard < pathfind::incursion::FORMATIONS);
            plan.sequence = Sequence::Relay;
            assert_eq!(formation(&plan), deck);
            plan.sequence = Sequence::Single;
            assert_eq!(formation(&plan), deck);
            plan.design.shape = Some([0; 8]);
            assert_eq!(formation(&plan), 0);
            plan.design.shape = Some([255; 8]);
            assert_eq!(formation(&plan), 2);
        }
    }

    #[test]
    fn switchback_replays_select_posts_for_the_active_objective() {
        use super::super::gate::Sequence::{Either, Single};
        for (sequence, timing, expected) in [(Single, 86, 0), (Either, 57, 1),
            (Single, 200, 2), (Single, 180, 2), (Either, 96, 3), (Either, 95, 1)]
        {
            let mut plan = Plan::default();
            plan.design.approach = place::Approach::Switchback;
            plan.design.shape = Some([0, 0, timing, 0, 0, 0, 0, 0]);
            plan.sequence = sequence;
            plan.objective = Zone::Yard;
            assert_eq!(formation(&plan), expected);
        }
    }

    #[test]
    fn every_garrison_fits_every_formation() {
        use pathfind::incursion::{FORMATIONS, formation as posts};
        for layout in 0..FORMATIONS {
            let row = posts([338., 23., 7.5], layout).unwrap();
            for scale in [place::Scale::Compact, place::Scale::Wide] {
                for pacing in [Pacing::Hold, Pacing::Reward, Pacing::Pressure, Pacing::Relief] {
                    let count = usize::from(defenders(scale, pacing));
                    assert!(count > 0 && count <= row.len());
                }
            }
        }
    }

    #[test]
    fn crew_waits_for_a_live_approach_on_either_fork() {
        let post = [287., 23., 4.];
        assert!(!approaching_post(Some([239., 23., 1.]), false, false, post));
        assert!(approaching_post(Some([275., -34., 1.]), false, false, post));
        assert!(!approaching_post(None, false, true, post));
        assert!(!approaching_post(Some([209., 23., 1.]), false, true, post));
        assert!(!approaching_post(Some([303., 23., 1.]), true, true, post));
        assert!(approaching_post(Some([243., 23., 1.]), false, true, post));
        assert!(approaching_post(Some([243., -34., 1.]), false, true, post));
        assert!(approaching_post(Some([320., -34., 1.]), false, true, post));
        use place::Scale::{Compact, Wide};
        assert_eq!(defenders(Wide, Pacing::Relief), 6);
        assert_eq!(defenders(Compact, Pacing::Hold), 10);
        assert_eq!(defenders(Wide, Pacing::Hold), 12);
        assert_eq!(defenders(Wide, Pacing::Pressure), 13);
    }

    #[test]
    fn checked_reserves_keep_menu_objectives_and_nonterminal_exits() {
        use super::super::gate::Sequence;
        for (word, sequence, exit) in [
            (5, Sequence::Single, place::Exit::Tunnel),
            (10, Sequence::Relay, place::Exit::Pass),
            (11, Sequence::Either, place::Exit::Pass),
        ] {
            let menu = MenuOptions::try_from(word).unwrap();
            for index in 1..=MAX_INDEX {
                let spare = Prepared::spare(index, menu, Some(&[]), &mut Vec::new()).unwrap().unwrap();
                assert_eq!(spare.plan.sequence, sequence);
                assert_eq!(spare.plan.design.environment, Some(place::Environment::Gorge));
                assert!(spare.plan.design.section.is_none());
                if index < MAX_INDEX {
                    assert_eq!(spare.plan.design.exit, exit);
                }
            }
            assert!(Prepared::spare(MAX_INDEX + 1, menu, Some(&[]), &mut Vec::new()).unwrap().is_none());
            // The reserve never repeats the stretch it follows.
            let gorge = Prepared::spare(1, menu, Some(&[]), &mut Vec::new()).unwrap().unwrap();
            let after = Prepared::spare(2, menu, Some(&[gorge.plan.design]), &mut Vec::new());
            let after = after.unwrap().unwrap().plan.design.environment;
            assert_eq!(after, Some(place::Environment::Ridge));
        }
    }

    #[test]
    fn a_warned_move_requires_a_current_view_and_never_changes_the_order() {
        struct Host(usize);
        impl GameLink for Host {
            fn has(&self, _: &str) -> bool {
                true
            }
            fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
                assert_eq!(method, ENCOUNTER);
                assert_eq!(
                    params,
                    json!({"action":"redirect","epoch":17,"index":1,"target":"yard"})
                );
                self.0 += 1;
                Ok(
                    json!({"phase":"active","target":"deck","pending_target":"yard",
                    "objective":"deck","objective_complete":false}),
                )
            }
        }
        let mut run = Run::new(17, &Config::default()).unwrap();
        run.index = 1;
        run.place = run.spare.take().unwrap().place;
        let route = deck_route(&run.place, false);
        let post = *route.last().unwrap();
        assert_eq!(route[route.len() - 2], run.place.deck);
        assert_eq!(deck_route(&run.place, true), run.place.to_deck);
        let [x, y, z] = run.place.yard;
        let yard = [x + 4., y, z];
        run.encounter = json!({"phase":"active","target":"deck","pending_target":null,
            "sequence":"either","objective":"deck","objective_complete":false,"alive":1,
            "enemies":[{"alive":true,"arrived":true,"position":post}]});
        let mut sample = Sample {
            tick: 0,
            pos: Some(run.place.deck),
            dead: false,
            in_vehicle: false,
        };
        for tick in (0..=120).step_by(6) {
            sample.tick = tick;
            run.encounter["at"]["map_ticks"] = json!(tick);
            run.track(&sample, false);
        }
        assert!(run.watch.visit().is_null(), "a required control");
        sample.pos = Some(yard);
        for tick in (126..=246).step_by(6) {
            sample.tick = tick;
            run.encounter["at"]["map_ticks"] = json!(tick);
            run.track(&sample, false);
        }
        assert_eq!(run.redirect_zone, Some(Zone::Yard));
        let decision = Decision {
            id: 1,
            source: "rush",
            obs_tick: 246,
            visit: run.watch.opportunity(),
            request: serde_json::from_value(json!({"action":"redirect","target":"yard",
                "run":"trial","epoch":17,"revision":0,"observation":run.watch.sequence,
                "reason":"Clear view of the yard."}))
            .unwrap(),
        };
        let mut host = Host(0);
        // Stepping back to the aisle puts the real sill in the way.
        run.encounter["enemies"][0]["position"] = json!(run.place.deck);
        sample.tick += 6;
        run.track(&sample, false);
        assert!(run.act(&mut host, &decision, sample.tick).is_err());
        assert_eq!(host.0, 0);
        run.encounter["enemies"][0]["position"] = json!(post);
        sample.tick += 6;
        run.track(&sample, false);
        let result = run.act(&mut host, &decision, sample.tick).unwrap();
        assert_eq!(host.0, 1);
        assert_eq!(result["pending_target"], "yard");
        assert_eq!(run.encounter["target"], "deck");
        assert_eq!(run.encounter["objective"], "deck");
        assert_eq!(run.watch.events.back().unwrap()["event"], "redirect_warned");
    }

    #[test]
    fn the_yard_patrol_can_see_voluntary_visits_at_both_dispatch_windows() {
        let mut run = Run::new(17, &Config::default()).unwrap();
        run.index = 1;
        for (side, scale) in [("north", "compact"), ("south", "wide")] {
            let design = serde_json::from_value(json!({"side":side, "scale":scale})).unwrap();
            run.place = place::build(1, &design).unwrap();
            let [x, y, z] = run.place.deck;
            let [a, b, c] = run.place.yard;
            run.encounter = json!({"phase":"active","target":"yard","pending_target":null,
                "sequence":"either","objective":"deck","objective_complete":false,"alive":1,
                "enemies":[{"alive":true,"arrived":true,"position":run.place.yard}]});
            for dx in [-3., 3.] {
                run.watch.interrupt();
                let window = [x + dx, y - y.signum() * 5.86, z];
                assert!(
                    clear_view(&run.place, window, [a + 4., b, c]),
                    "{side} {dx}"
                );
                for tick in (0..=120).step_by(6) {
                    let sample = Sample {
                        tick,
                        pos: Some(window),
                        dead: false,
                        in_vehicle: false,
                    };
                    run.encounter["at"]["map_ticks"] = json!(tick);
                    run.track(&sample, false);
                }
                assert_eq!(run.redirect_zone, Some(Zone::Deck), "{side} {dx}");
            }
        }
    }

    #[test]
    fn elevated_service_deck_and_terminal_have_real_boundaries() {
        let mut run = Run::new(17, &Config::default()).unwrap();
        run.index = MAX_INDEX;
        run.place = place::build(MAX_INDEX, &Default::default()).unwrap();
        let sample = |p| Sample {
            tick: 0,
            pos: Some(p),
            dead: false,
            in_vehicle: false,
        };
        let [x, y, z] = run.place.deck;
        assert_eq!(run.zone(&sample([x, y, z]), false), "deck");
        assert_ne!(run.zone(&sample([x, y, run.place.yard[2]]), false), "deck");
        assert_ne!(run.zone(&sample([x, y + 9., z]), false), "deck");
        let gate = run.place.reveal_x;
        let floor = run.place.exit[2];
        assert!(run.at_exit([gate, 0., floor]));
        assert!(!run.at_exit([gate, 20., floor]));
        assert!(!run.at_exit([gate, 0., floor + 8.]));
        assert!(!run.at_exit([gate - 1., 0., floor]));
    }
}

#[test]
fn pace_recovers_and_rewards_before_pressing_again() {
    use Pacing::*;
    assert_eq!(Hold.choose(false, false, true, false), Pressure);
    assert_eq!(Pressure.choose(false, false, true, false), Hold);
    assert_eq!(Pressure.choose(false, true, true, false), Reward);
    assert_eq!(Hold.choose(false, false, false, true), Reward);
    assert_eq!(Reward.choose(true, true, true, true), Relief);
    assert_eq!(Relief.choose(false, false, false, false), Hold);
}

#[test]
fn the_director_garrisons_a_checked_island_camp_unless_granting_relief() {
    use place::{Design, Environment, Kind};
    let mut shape = [90, 0, 40, 255, 170, 60, 30, 200];
    let plan = |shape: [u8; 8], squad_size| Plan {
        design: Design {
            environment: Some(Environment::Island),
            kind: Kind::Shore,
            shape: Some(shape),
            ..Default::default()
        },
        squad_size,
        ..Plan::default()
    };
    let large = plan(shape, 8);
    let site = place::build(2, &large.design).unwrap();
    assert!(island_camp(&site, &large, Pacing::Hold));
    assert!(island_camp(&site, &large, Pacing::Pressure));
    assert!(!island_camp(&site, &large, Pacing::Relief));
    assert!(!island_camp(&site, &plan(shape, 5), Pacing::Hold));
    // A 64 wu island has no camp for Studio to check.
    shape[3] = 0;
    let small = plan(shape, 8);
    let site = place::build(2, &small.design).unwrap();
    assert!(!island_camp(&site, &small, Pacing::Hold));
}
