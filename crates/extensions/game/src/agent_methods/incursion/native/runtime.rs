//! Native open-kit calls, exclusively on the private game tick.
use super::reinforcement::Seat;
use super::*;
use crate::{
    actor_net::squads::Placement,
    firefight::{
        feature::AgentSource,
        guest::{self, KitLayout},
        runtime::TestPhase,
    },
};
use agent::hot::region::{
    BEACHES, CROSSING_POST, FLIGHTS, PATROLS, STORES_OFFSETS, beach_index, beach_posts, camp_index,
    camp_posts,
};
use guest_layout::entry::GuestCall;

pub(super) mod passenger;

fn no_waves() -> Result<(), String> {
    let source = AgentSource::installed()
        .0
        .ok_or("Firefight kit runtime unavailable")?;
    let rt = source.lock();
    if rt.running().is_some() || rt.test_phase() != TestPhase::Off {
        return Err("native Incursion cannot share squad slots with waves".into());
    }
    Ok(())
}

pub(super) fn active(m: &dyn GuestMemory) -> Result<(), String> {
    no_waves()?;
    if !guest::ai_globals(m)
        .map_err(|e| format!("{e:?}"))?
        .is_some_and(|g| g.initialised && g.on)
    {
        return Err("the native AI update is off or uninitialised".into());
    }
    Ok(())
}

// Hunts on the ramp and in stores, calm orders at the approach and landing.
fn valid_banks(zones: &[guest::KitZone], hunt: &[Option<u16>], hold: &[Option<u16>]) -> bool {
    zones.len() == FLIGHTS + PATROLS
        && hunt.len() == 2 * FLIGHTS
        && hold.len() == 2 * FLIGHTS + PATROLS
        && zones[..FLIGHTS].iter().enumerate().all(|(i, z)| {
            z.index == i as u16
                && z.starts.len() == 6 + STORES_OFFSETS.len()
                && hunt[i] == Some(i as u16)
                && hunt[FLIGHTS + i] == Some((FLIGHTS + i) as u16)
                && hold[i] == Some((2 * FLIGHTS + i) as u16)
                && hold[FLIGHTS + i] == Some((3 * FLIGHTS + i) as u16)
        })
        && zones[FLIGHTS..].iter().enumerate().all(|(i, z)| {
            z.index == (FLIGHTS + i) as u16 && z.starts.len() == 4
                && hold[2 * FLIGHTS + i] == Some((4 * FLIGHTS + i) as u16)
        })
}

fn kit(m: &dyn GuestMemory, index: u8) -> Result<KitLayout, String> {
    let mut kit = guest::read_kit(m)
        .map_err(|e| format!("reading the local squad kit: {e:?}"))?
        .ok_or("the Incursion starter has no open squad kit")?;
    if !kit.bases.is_empty() || !valid_banks(&kit.zones, &kit.hunt_orders, &kit.hold_orders) {
        return Err("Incursion requires the campaign ramp zones and orders".into());
    }
    // The shared Firefight layout has room for one bank. Resolve by name
    // on every read so a changed squad row cannot authorize retirement.
    let records = agent::sim::ai::squads(m).map_err(|e| format!("{e:?}"))?;
    kit.squads.fill(None);
    for (local, slot) in slots(index).into_iter().enumerate() {
        let name = format!("ff_slot_{slot:02}");
        let mut rows = records.iter().filter(|(r, _)| r.name == name);
        let row = &rows.next().ok_or("missing native slot")?.0;
        if row.starts == 0 || rows.next().is_some() {
            return Err(format!("invalid or duplicate open-kit slot {slot}"));
        }
        kit.squads[local] = Some(row.index);
    }
    Ok(kit)
}

// Palette row zero belongs to the stage-one multiplayer kit. Never use it
// as a substitute for missing campaign data.
fn campaign_classes(m: &dyn GuestMemory, k: &KitLayout) -> Result<[u16; 4], String> {
    use ::firefight::Faction::{Covenant, Human};
    let root = m
        .u32(guest_layout::points::SCENARIO.base)
        .map_err(|e| format!("{e:?}"))?;
    let rows =
        guest::block(m, root, guest::scenario::CHARACTER_PALETTE).map_err(|e| format!("{e:?}"))?;
    let mut ids = [u16::MAX; 4];
    for (i, (name, faction)) in [
        ("marine", Human),
        ("campaign_elite", Covenant),
        ("grunt", Covenant),
    ]
    .into_iter()
    .enumerate()
    {
        let row = (i + 1) as u16;
        if !k.classes.iter().any(|(n, r)| n == name && *r == row)
            || k.factions.get(&row) != Some(&faction)
        {
            return Err(format!("missing campaign class {name} in row {row}"));
        }
        guest::character_ready(m, row).map_err(|e| format!("campaign class {name}: {e}"))?;
        let entry = rows
            .get(usize::from(row))
            .ok_or("missing class palette entry")?;
        let id = m.u32(*entry + 4).map_err(|e| format!("{e:?}"))? as u16;
        if id == u16::MAX || ids[..i].contains(&id) {
            return Err(format!("invalid or duplicate campaign character {name}"));
        }
        ids[i] = id;
    }
    // The optional donor kit supplies a shieldless Jackal with a beam
    // rifle. The three ordinary classes still work on smaller installs.
    if k.classes.iter().any(|(n, r)| n == "jackal_sniper" && *r == 4)
        && k.factions.get(&4) == Some(&Covenant)
        && guest::character_ready(m, 4).is_ok()
        && let Some(&entry) = rows.get(4)
        && let Ok(tag) = m.u32(entry + 4)
        && !ids.contains(&(tag as u16))
    {
        ids[3] = tag as u16;
    }
    Ok(ids)
}

pub(in super::super) fn ready(m: &dyn GuestMemory) -> Result<(), String> {
    local_team(m)?;
    no_waves()?;
    if !guest::ai_globals(m)
        .map_err(|e| format!("{e:?}"))?
        .is_some_and(|g| g.initialised)
    {
        return Err("native AI was not initialised at map load".into());
    }
    let k = kit(m, 1)?;
    kit(m, 2)?;
    campaign_classes(m, &k)?;
    Ok(())
}

// The engine's own team relation, also used by native perception. See
// sim-ai/src/x/game.rs::game_team_is_enemy. Do not synthesize contact or change relations.
async fn opposed(cx: &Cx, a: u8, b: u8) -> Result<bool, String> {
    let call = GuestCall::new(calls::INCURSION_TEAM_TEST)
        .ecx(a.into())
        .esi(b.into());
    guest::call(cx, call)
        .await
        .map(|r| r.eax as u8 != 0)
        .map_err(|e| e.to_string())
}

fn zone_for([x, y, z]: Point, zones: &[guest::KitZone]) -> Result<u8, String> {
    // Resolve by the bound geometry, independent of the order in which
    // the map builder enumerated the lateral offsets.
    let (_, floor, rise) = profile(y as i32)
        .filter(|&(_, floor, rise)| y == y as i32 as f32 && (z - (floor + rise)).abs() <= 0.125)
        .ok_or("invalid campaign flight")?;
    let mut matches = zones.iter().filter(|zone| {
        zone.starts.len() == 6 + STORES_OFFSETS.len()
            && zone.starts[6..]
                .iter()
                .zip(STORES_OFFSETS)
                .all(|(&([px, py, pz], frame), dx)| {
                    frame == u16::MAX
                        && px == x + 2. + dx
                        && py == y
                        && (pz - (floor + 0.03)).abs() < 0.001
                })
            && zone
                .starts
                .iter()
                .zip([-51.5, -50.5, -8.5, -5.5, -2.5, 0.5])
                .all(|(&([px, py, pz], frame), dx)| {
                    let height = if dx < -10. { floor } else { floor + rise };
                    frame == u16::MAX && px == x + dx && py == y && (pz - height).abs() < 0.001
                })
    });
    let zone = matches.next().ok_or("no campaign zone on the bound ramp")?;
    if matches.next().is_some() {
        return Err("duplicate campaign zones on the bound ramp".into());
    }
    Ok(zone.index as u8)
}

// Reserve slots 0 to 5 belong to the aircraft (a Phantom's full bay,
// `ford::waves::FULL_LOAD`). Keep the island guards out of both the wave
// counters and the objective roster: the beach sentries, a peninsula's
// crossing guard, then the camp's two guards.
const BEACH_START: usize = 6;
const CROSSING_SLOT: usize = 8;
const CAMP_START: usize = 9;
const CAMP_GUARDS: usize = 2;

/// The two offshore zones a walk can bind: the beach saddle and, on a 96
/// or 128 wu island, the camp on its east plain.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shore {
    Beach,
    Camp,
}

impl Shore {
    fn zone(self, ordinal: usize) -> usize {
        match self {
            Shore::Beach => FLIGHTS + ordinal,
            Shore::Camp => FLIGHTS + BEACHES + ordinal,
        }
    }

    fn role(self, local: usize) -> &'static str {
        match self {
            Shore::Beach if local == CROSSING_SLOT => "crossing_guard",
            Shore::Beach => "shore_guard",
            Shore::Camp => "camp_guard",
        }
    }
}

#[derive(Clone, Copy)]
enum Deployment {
    Mainland,
    Drop(Seat),
    /// `ordinal` counts from the first zone of its kind. `crossing` adds a
    /// peninsula's guard to the beach.
    Shore { shore: Shore, ordinal: usize, posts: [Point; 4], crossing: bool },
}

fn shore_zone(
    shore: Shore,
    index: u8,
    y: i32,
    zones: &[guest::KitZone],
    crossing: bool,
) -> Result<Deployment, String> {
    let (ordinal, posts) = match shore {
        Shore::Beach => (beach_index(index, y).ok_or("no beach for this flight")?, beach_posts(index, y)?),
        Shore::Camp => (camp_index(index, y).ok_or("no camp for this flight")?, camp_posts(index, y)?),
    };
    let zone = shore.zone(ordinal);
    let z = zones.get(zone).ok_or("missing native island zone")?;
    if usize::from(z.index) != zone || !z.starts.iter().copied().eq(posts.map(|p| (p, u16::MAX))) {
        return Err(format!("{shore:?} starts disagree with the live island"));
    }
    Ok(Deployment::Shore { shore, ordinal, posts, crossing: crossing && shore == Shore::Beach })
}

fn sentries(defenders: u8) -> usize {
    if defenders >= 8 { 2 } else { 1 }
}

fn sentry_post(posts: &[Point; 4], defenders: u8, local: usize) -> Point {
    // Both banks put the foot of the switchback on the east. A lone
    // guard takes that start but still owns the first shore squad slot.
    if sentries(defenders) == 1 {
        posts[1]
    } else {
        posts[local - BEACH_START]
    }
}

// The spare bank's locals for one shore, in placement order.
fn shore_slots(shore: Shore, defenders: u8, crossing: bool) -> Vec<usize> {
    match shore {
        Shore::Beach => (BEACH_START..BEACH_START + sentries(defenders))
            .chain(crossing.then_some(CROSSING_SLOT))
            .collect(),
        Shore::Camp => (CAMP_START..CAMP_START + CAMP_GUARDS).collect(),
    }
}

fn shore_post(shore: Shore, posts: &[Point; 4], defenders: u8, local: usize) -> Point {
    match shore {
        Shore::Beach if local == CROSSING_SLOT => posts[CROSSING_POST],
        Shore::Beach => sentry_post(posts, defenders, local),
        Shore::Camp => posts[local - CAMP_START],
    }
}

// An Elite leads the beach from eleven mainland defenders and the camp
// from ten. Every other island guard is a Grunt.
fn shore_class(shore: Shore, defenders: u8, local: usize) -> u16 {
    match shore {
        Shore::Beach if defenders >= 11 && local == BEACH_START => 2,
        Shore::Camp if defenders >= 10 && local == CAMP_START => 2,
        _ => 3,
    }
}

// Beach guards face the mainland. Camp guards look back down the trail,
// which comes in from the west on the landing's side of the plain.
fn shore_yaw(shore: Shore, y: f32) -> f32 {
    match shore {
        Shore::Beach => -y.signum() * std::f32::consts::FRAC_PI_2,
        Shore::Camp => (-y.signum()).atan2(-1.),
    }
}

impl Roster {
    fn patrol(&mut self, shore: Shore) -> &mut Patrol {
        match shore {
            Shore::Beach => &mut self.beach,
            Shore::Camp => &mut self.camp,
        }
    }
}

// Each mainland order bank is exactly one entry per flight. The extra
// island zones only have holds at the end of the last bank.
fn mainland_order(
    zone: usize,
    target: orders::Target,
    hunt: &[Option<u16>],
    hold: &[Option<u16>],
) -> Option<u16> {
    use column::Area;
    use orders::Target;
    if zone >= FLIGHTS {
        return None;
    }
    let order = match target {
        Target::Calm(Area::Approach) | Target::Attack(Area::Approach) => hold.get(zone),
        Target::Calm(Area::Landing) => hold.get(FLIGHTS + zone),
        Target::Guard | Target::Attack(Area::Landing) => hunt.get(zone),
        Target::Stores => hunt.get(FLIGHTS + zone),
    };
    order.copied().flatten()
}

impl Job {
    pub(super) async fn place(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        self.deploy(cx, scratch, Deployment::Mainland).await?;
        self.place_pickups(cx, scratch).await?;
        self.place_flag(cx, scratch).await
    }

    // Both banks use the same live floor, palette and ownership checks. A
    // reserve is never appended to the Director's frozen objective roster.
    pub(super) async fn drop_troop(&self, cx: &Cx, scratch: u32, seat: Seat) -> Result<(), String> {
        self.deploy(cx, scratch, Deployment::Drop(seat)).await
    }

    async fn deploy(
        &self,
        cx: &Cx,
        scratch: u32,
        deployment: Deployment,
    ) -> Result<(), String> {
        let reserve = match deployment {
            Deployment::Drop(seat) => Some(seat),
            _ => None,
        };
        let shore = match deployment {
            Deployment::Shore { shore, .. } => Some(shore),
            _ => None,
        };
        let bank = if reserve.is_some() || shore.is_some() {
            self.spare()
        } else {
            self.site
        };
        let k = cx.read(|m| {
            self.authorize(m, true)?;
            ready(m)?;
            kit(m, bank)
        })?;
        let classes = cx.read(|m| campaign_classes(m, &k))?;
        if matches!(deployment, Deployment::Mainland) {
            self.roster().sniper = classes[3] != u16::MAX && self.defenders >= 12
                && self.intent.deck[1].abs() >= 48.;
        }
        let zone = match deployment {
            Deployment::Shore { shore, ordinal, .. } => shore.zone(ordinal) as u8,
            _ => zone_for(self.intent.deck, &k.zones)?,
        };
        // Face the arriving fork once. Native perception owns all later turns.
        let approach = cx
            .read(|m| body(m, None).map(|b| b.at))
            .ok_or("missing native player at approach")?;
        let slots = slots(bank);
        let away = agent_proto::hot::incursion_defender_team(self.home);
        if opposed(cx, self.home, self.home).await?
            || (self.defenders > 1 && opposed(cx, away, away).await?)
            || !opposed(cx, self.home, away).await?
            || !opposed(cx, away, self.home).await?
            || (self.home != 1 && !opposed(cx, away, 1).await?)
        {
            return Err("game allegiance did not confirm both native sides".into());
        }
        let span: Vec<usize> = match deployment {
            Deployment::Mainland => (0..=usize::from(self.defenders)).collect(),
            Deployment::Drop(s) => vec![s.ordinal],
            Deployment::Shore { shore, crossing, .. } => shore_slots(shore, self.defenders, crossing),
        };
        for local in span {
            let slot = slots[local];
            let i = reserve.map_or(local, |s| s.post);
            let row = match deployment {
                Deployment::Mainland => self.roster().post_class(i),
                Deployment::Drop(s) => s.row(),
                Deployment::Shore { shore, .. } => shore_class(shore, self.defenders, local),
            };
            let character = classes[usize::from(row - 1)];
            let team = if i == 0 { self.home } else { away };
            let squad = guest::squad_index(&k, local as u8).map_err(|e| e.to_string())?;
            let [x, y, z] = match deployment {
                Deployment::Mainland => self.intent.post(i),
                Deployment::Drop(s) => s.at,
                Deployment::Shore { shore, posts, .. } => shore_post(shore, &posts, self.defenders, local),
            };
            let height = reserve.map(|s| cx.read(|m| s.height(m))).transpose()?;
            let top = height.map_or(z + 0.25, |h| h + 1.6);
            let ground = guest::ground(cx, scratch, [x, y], top, z - 0.25)
                .await
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("no live floor for native slot {slot}"))?;
            if (ground - z).abs() > 0.125 {
                return Err(format!("wrong live floor for native slot {slot}"));
            }
            let point = [x, y, ground];
            let spot = ::firefight::Spot::from_world(
                point,
                Some(0.),
                Some(match shore {
                    Some(shore) => shore_yaw(shore, y),
                    None => post_yaw(i, point, approach, self.yard),
                }),
            )
            .map_err(|e| e.to_string())?;
            let p = Placement {
                slot: local as u8,
                character: row,
                count: 1,
                zone,
                team,
                weapon_tier: 0,
                at: Some(spot),
            };
            cx.write(|m| -> Result<(), String> {
                self.authorize(m, true)?;
                no_waves()?;
                if let Some(seat) = reserve {
                    self.check_arrival(m, seat)?;
                    if !lift::column(m, &agent::hot::instances::latest().1, point, top - 1.6) {
                        return Err("blocked Phantom descent".into());
                    }
                }
                if !body(m, None).is_some_and(|p| distance2(p.at, point) > 9.0) {
                    return Err("native start occupied by or too near local player".into());
                }
                owned_slot(m, squad, &[])?;
                clear_post(m, point)?;
                if actors(m)?
                    .iter()
                    .any(|a| distance2(a.position, point) < 2.25)
                {
                    return Err(format!("native slot {slot} or its start is occupied"));
                }
                guest::switch_ai_on(m).map_err(|e| format!("{e:?}"))?;
                active(m)
            })?;
            if let Some(shore) = shore {
                self.roster().patrol(shore).attempted.push((slot, squad));
            } else if reserve.is_some() {
                self.roster().reserve.attempted.push((slot, squad));
            } else {
                self.roster().attempted.push((slot, squad));
            }
            let result = if i == 0 {
                guest::place_incursion_marine(cx, &k, p, spot, scratch).await
            } else {
                guest::place_squad_around(cx, &k, p, spot, scratch).await
            };
            // Reconcile even when the team call failed after creating a unit.
            let rows = cx.read(actors)?;
            let added: Vec<_> = rows.iter().filter(|a| a.squad == squad).collect();
            for a in &added {
                let member = Member {
                    role: if let Some(shore) = shore {
                        shore.role(local)
                    } else if reserve.is_some() {
                        "reinforcement"
                    } else if i == 0 {
                        "crew"
                    } else {
                        "defender"
                    },
                    slot,
                    squad,
                    rider_squad: None,
                    driver_of: None,
                    actor: a.datum,
                    unit: a.unit,
                    team,
                    position: a.position,
                    alive: true,
                    class_row: row,
                    character,
                    opposed_to_player: i != 0,
                };
                if let Some(shore) = shore {
                    self.roster().patrol(shore).members.push(member);
                } else if reserve.is_some() {
                    self.roster().reserve.members.push(member);
                } else {
                    self.roster().members.push(member);
                }
            }
            result.map_err(|e| format!("native slot {slot}: {e}"))?;
            let [a] = added.as_slice() else {
                return Err(format!(
                    "native slot {slot} produced {} actors",
                    added.len()
                ));
            };
            if a.character != character || a.team != team || !(distance2(a.position, point) <= 0.25)
            {
                return Err(format!(
                    "native slot {slot} squad {squad} row {row} mismatch: expected character \
                     {character:#06x} team {team} at {point:?}, got character {:#06x} team {} \
                     at {:?} (distance {}, limit 0.5)",
                    a.character,
                    a.team,
                    a.position,
                    distance2(a.position, point).sqrt()
                ));
            }
            if let Deployment::Shore { shore, ordinal, .. } = deployment {
                // Island holds follow both mainland banks, one per island zone.
                let order = k.hold_orders[FLIGHTS + shore.zone(ordinal)]
                    .ok_or("missing island hold order")?;
                cx.read(|m| {
                    self.authorize(m, true)?;
                    if !owned_slot(m, squad, &self.roster().patrol(shore).members)? {
                        return Err("island sentry lost before order".to_string());
                    }
                    Ok(())
                })?;
                set_order(cx, squad, order).await?;
            } else if let (Some(seat), Some(height)) = (reserve, height) {
                let order = k.hunt_orders[usize::from(zone)].ok_or("missing reserve hunt order")?;
                self.embark(cx, seat, point, height, order).await?;
            }
        }
        Ok(())
    }

    pub(super) async fn order(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        self.assign(cx, false).await?;
        if let Err(error) = self.guard(cx, scratch, Shore::Beach).await {
            self.roster().beach.error = Some(error);
        }
        // The Director opts a larger island's camp in as a second area.
        if self.island_camp
            && let Err(error) = self.guard(cx, scratch, Shore::Camp).await
        {
            self.roster().camp.error = Some(error);
        }
        self.deploy_outpost(cx, scratch).await;
        self.launch_convoy(cx, scratch).await;
        Ok(())
    }

    // The camp binds only beside a bound beach. A peninsula's beach adds
    // the crossing guard.
    async fn guard(&self, cx: &Cx, scratch: u32, shore: Shore) -> Result<(), String> {
        let walk = self.binding()?;
        let bound = match shore {
            Shore::Beach => walk.beach,
            Shore::Camp => walk.beach.and(walk.camp),
        };
        let Some(strip) = bound else { return Ok(()) };
        let crossing = walk.beach.is_some_and(|b| b.causeway);
        let deployment = cx.read(|m| {
            let k = kit(m, self.spare())?;
            shore_zone(shore, walk.index, walk.y, &k.zones, crossing)
        })?;
        if !matches!(deployment, Deployment::Shore { posts, .. } if posts == strip.posts) {
            return Err("island binding changed".into());
        }
        self.deploy(cx, scratch, deployment).await
    }

    pub(super) async fn assign(&self, cx: &Cx, pursuit: bool) -> Result<usize, String> {
        let targets = std::array::from_fn(|i| {
            if !pursuit {
                Some(orders::initial(self.defenders, i))
            } else if can_intercept(i) && !in_transit(self.defenders, i) {
                Some(orders::Target::Calm(column::Area::Approach))
            } else {
                None
            }
        });
        self.issue(cx, targets, pursuit).await
    }

    pub(super) async fn issue(&self, cx: &Cx, targets: [Option<orders::Target>; MAX_DEFENDERS+1], live: bool) -> Result<usize, String> {
        let mut assigned = 0;
        let k = cx.read(|m| kit(m, self.site))?;
        let zone = usize::from(zone_for(self.intent.deck, &k.zones)?);
        for i in 0..=usize::from(self.defenders) {
            let Some(target) = targets[i] else { continue };
            let command = cx.read(|m| -> Result<_, String> {
                self.authorize(m, true)?;
                if live && self.completed.load(Ordering::Acquire) {
                    return Ok(None);
                }
                active(m)?;
                self.sample(m)?;
                let roster = self.roster();
                let actor = roster.members.get(i).ok_or("missing ordered member")?;
                if !actor.alive || actor.rider_squad.is_some() {
                    return Ok(None);
                }
                if guest::squad_index(&k, i as u8).map_err(|e| e.to_string())? != actor.squad
                    || !owned_slot(m, actor.squad, &roster.members)?
                {
                    return Err("native squad changed before its area order".into());
                }
                let order = mainland_order(zone, target, &k.hunt_orders, &k.hold_orders)
                    .ok_or("missing native ramp order")?;
                Ok(Some((actor.squad, order)))
            })?;
            if let Some((squad, order)) = command {
                set_order(cx, squad, order).await?;
                if matches!(target, orders::Target::Attack(_)) {
                    // Radio a single sighting on dispatch. Patrols and
                    // passing columns know only what they can perceive.
                    guest::see_players(cx, squad).await.map_err(|e| e.to_string())?;
                }
                assigned += 1;
            }
        }
        Ok(assigned)
    }

    pub(super) async fn erase(&self, cx: &Cx) -> Result<(), String> {
        self.erase_carrier(cx).await?;
        self.erase_flag(cx).await?;
        let roster = self.roster().clone();
        for patrol in [&roster.camp, &roster.beach] {
            self.erase_bank(cx, self.spare(), BEACH_START, &patrol.attempted, &patrol.members).await?;
        }
        self.erase_bank(
            cx,
            self.spare(),
            0,
            &roster.reserve.attempted,
            &roster.reserve.members,
        )
        .await?;
        self.erase_bank(cx, self.site, 0, &roster.attempted, &roster.members)
            .await?;
        self.erase_convoy(cx).await?;
        self.erase_outpost(cx).await?;
        self.erase_pickups(cx).await
    }

    async fn erase_bank(
        &self,
        cx: &Cx,
        bank: u8,
        start: usize,
        attempted: &[(u8, u16)],
        members: &[Member],
    ) -> Result<(), String> {
        // A patrol's slots need not be consecutive: a lone beach sentry
        // and the crossing guard skip one. Each must still lie in the bank
        // at or after `start`.
        for &(slot, squad) in attempted {
            let local = slots(bank)
                .iter()
                .position(|&s| s == slot)
                .filter(|&local| local >= start)
                .ok_or("native retirement bank changed")?;
            let check = |m: &dyn GuestMemory| -> Result<_, String> {
                self.authorize(m, false)?;
                no_waves()?;
                let k = kit(m, bank)?;
                if guest::squad_index(&k, local as u8).map_err(|e| e.to_string())? != squad {
                    return Err("native slot mapping changed".into());
                }
                Ok((k, owned_slot(m, squad, members)?))
            };
            let (k, occupied) = cx.read(check)?;
            if !occupied {
                continue;
            }
            guest::erase_squad(cx, &k, local as u8)
                .await
                .map_err(|e| e.to_string())?;
            if cx.read(check)?.1 {
                return Err(format!("native slot {slot} was not retired"));
            }
        }
        Ok(())
    }
}

fn can_intercept(i: usize) -> bool {
    i != 0 && matches!(agent::hot::region::defender_surface(i - 1), 2 | 3)
}

pub(super) async fn set_order(cx: &Cx, squad: u16, order: u16) -> Result<(), String> {
    guest::call(
        cx,
        GuestCall::new(guest_layout::points::AI_SET_ORDERS.base)
            .eax(u32::from(squad))
            .ecx(u32::from(order)),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("native ramp order {order}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pursuit_can_use_the_upper_guards_even_after_the_ramp_falls() {
        assert_eq!((0..=6).filter(|&i| can_intercept(i)).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn every_packed_flight_resolves_its_own_starts_and_order_banks() {
        let mut zones = vec![];
        let mut anchors = vec![];
        for index in 0..4 {
            for offset in agent::hot::region::OFFSETS {
                let (turn, floor, rise) = profile(offset).unwrap();
                let foot = 224. + 256. * index as f32 + turn;
                let y = offset as f32;
                let top = floor + rise;
                let starts = [
                    (0.5, floor),
                    (1.5, floor),
                    (43.5, top),
                    (46.5, top),
                    (49.5, top),
                    (52.5, top),
                ]
                .into_iter()
                .chain(STORES_OFFSETS.map(|dx| (54. + dx, floor + 0.03)))
                .map(|(dx, z)| ([foot + dx, y, z], u16::MAX))
                .collect();
                zones.push(guest::KitZone {
                    index: zones.len() as u16,
                    point: [foot + 1., y, floor],
                    roles: 0,
                    starts,
                });
                anchors.push([foot + 52., y, top]);
            }
        }
        for index in 1..=4 {
            for y in [56, -56] {
                let posts = beach_posts(index, y).unwrap();
                let zone = zones.len();
                zones.push(guest::KitZone {
                    index: zone as u16,
                    point: posts[0],
                    roles: 0,
                    starts: posts.map(|p| (p, u16::MAX)).into(),
                });
                assert!(matches!(shore_zone(Shore::Beach, index, y, &zones, true),
                    Ok(Deployment::Shore { ordinal, crossing: true, .. }) if ordinal + FLIGHTS == zone));
                zones[zone].starts.swap(0, 1);
                assert!(shore_zone(Shore::Beach, index, y, &zones, false).is_err());
                zones[zone].starts.swap(0, 1);
            }
        }
        use agent::hot::region::{camp_index, camp_posts};
        for index in 1..=4 {
            for y in [56, -56] {
                let posts = camp_posts(index, y).unwrap();
                let zone = zones.len();
                assert_eq!(zone, FLIGHTS + BEACHES + camp_index(index, y).unwrap());
                zones.push(guest::KitZone {
                    index: zone as u16,
                    point: posts[0],
                    roles: 0,
                    starts: posts.map(|p| (p, u16::MAX)).into(),
                });
                // A camp never takes the crossing guard.
                assert!(matches!(shore_zone(Shore::Camp, index, y, &zones, true),
                    Ok(Deployment::Shore { shore: Shore::Camp, crossing: false, ordinal, .. })
                        if Shore::Camp.zone(ordinal) == zone));
                assert!(shore_zone(Shore::Beach, index, y, &zones[..zone], false).is_ok());
                assert!(shore_zone(Shore::Camp, index, y, &zones[..zone], false).is_err());
            }
        }
        assert!(shore_zone(Shore::Beach, 1, 23, &zones, false).is_err());
        assert!(shore_zone(Shore::Camp, 1, 23, &zones, false).is_err());
        let mut hunt: Vec<_> = (0..2 * FLIGHTS).map(|i| Some(i as u16)).collect();
        let mut hold: Vec<_> = (2 * FLIGHTS..4 * FLIGHTS + PATROLS).map(|i| Some(i as u16)).collect();
        assert!(valid_banks(&zones, &hunt, &hold));
        // A starter without the camp zones and orders is refused.
        assert!(!valid_banks(&zones[..FLIGHTS + BEACHES], &hunt, &hold[..2 * FLIGHTS + BEACHES]));
        for i in 0..FLIGHTS {
            assert_eq!(mainland_order(i, orders::Target::Stores, &hunt, &hold), Some((FLIGHTS + i) as u16));
            let landing = orders::Target::Calm(column::Area::Landing);
            assert_eq!(mainland_order(i, landing, &hunt, &hold), Some((3 * FLIGHTS + i) as u16));
        }
        assert_eq!(mainland_order(FLIGHTS, orders::Target::Guard, &hunt, &hold), None);
        hold.swap(2 * FLIGHTS, 2 * FLIGHTS + 1);
        assert!(!valid_banks(&zones, &hunt, &hold));
        hold.swap(2 * FLIGHTS, 2 * FLIGHTS + 1);
        assert!(!valid_banks(&zones, &hunt, &hold[..FLIGHTS]));
        hold.swap(FLIGHTS - 1, FLIGHTS);
        assert!(!valid_banks(&zones, &hunt, &hold));
        hold.swap(FLIGHTS - 1, FLIGHTS);
        assert!(!valid_banks(&zones[..16], &hunt[..32], &hold[..16]));
        hunt.swap(FLIGHTS - 1, FLIGHTS);
        assert!(!valid_banks(&zones, &hunt, &hold));
        for (i, deck) in anchors.into_iter().enumerate() {
            assert_eq!(zone_for(deck, &zones), Ok(i as u8));
            zones[i].starts[6].0[2] = deck[2];
            assert!(zone_for(deck, &zones).is_err());
        }
    }

    #[test]
    fn lone_guard_covers_the_switchback_and_keeps_the_dismount_clear() {
        for index in 1..=4 {
            let origin = 224. + 256. * f32::from(index - 1);
            for y in [56, -56] {
                let posts = beach_posts(index, y).unwrap();
                let path = agent_proto::hot::lookout_path(origin, (y as f32).signum());
                for defenders in 1..=7 {
                    let guard = sentry_post(&posts, defenders, BEACH_START);
                    assert_eq!(guard, posts[1]);
                    // The drive ends at path[0]. Leave the parked Warthog
                    // and the full three-unit player exclusion clear there.
                    assert!(distance2(guard, path[0]) > 9.);
                    assert!(distance2(guard, path[1]) < 1.);
                }
                for defenders in 8..=12 {
                    assert_eq!(sentry_post(&posts, defenders, BEACH_START), posts[0]);
                    assert_eq!(sentry_post(&posts, defenders, BEACH_START + 1), posts[1]);
                }
            }
        }
    }

    #[test]
    fn island_patrol_shares_neither_the_objective_nor_drop_slots() {
        assert_eq!(sentries(1), 1);
        assert_eq!(sentries(7), 1);
        for index in 1..=4 {
            let mainland = slots(index);
            let bank = slots(1 + index % 2);
            let guards = &bank[BEACH_START..BEACH_START + sentries(12)];
            assert_eq!(guards.len(), 2);
            for slot in guards {
                assert!(!mainland.contains(slot) && !bank[..2].contains(slot));
            }
        }
    }

    #[test]
    fn island_guards_fill_distinct_spare_slots_and_posts_within_the_bank() {
        use agent::hot::region::{MAX_DEFENDERS, OPENING_SLOT, camp_posts};
        for index in 1..=4 {
            let mainland = slots(index);
            let bank = slots(1 + index % 2);
            for y in [56, -56] {
                let beach = beach_posts(index, y).unwrap();
                let camp = camp_posts(index, y).unwrap();
                for defenders in 1..=MAX_DEFENDERS as u8 {
                    for crossing in [false, true] {
                        let beach_slots = shore_slots(Shore::Beach, defenders, crossing);
                        let camp_slots = shore_slots(Shore::Camp, defenders, crossing);
                        assert_eq!(beach_slots.len(), sentries(defenders) + usize::from(crossing));
                        assert_eq!(camp_slots.len(), CAMP_GUARDS);
                        let locals: Vec<_> = beach_slots.iter().chain(&camp_slots).copied().collect();
                        for (n, &local) in locals.iter().enumerate() {
                            // Never a drop seat, the other bank or a repeat,
                            // and every slot inside the 14-slot bank.
                            assert!(local >= 2 && local <= MAX_DEFENDERS);
                            assert!(!locals[..n].contains(&local));
                            assert!(!mainland.contains(&bank[local]));
                            assert!(usize::from(bank[local]) < OPENING_SLOT);
                        }
                        let posts: Vec<_> = beach_slots
                            .iter()
                            .map(|&l| shore_post(Shore::Beach, &beach, defenders, l))
                            .collect();
                        for (n, p) in posts.iter().enumerate() {
                            assert!(!posts[..n].contains(p), "{defenders} {crossing}");
                        }
                        if crossing {
                            assert_eq!(posts.last(), Some(&beach[CROSSING_POST]));
                        }
                        let guards = camp_slots.iter().map(|&l| shore_post(Shore::Camp, &camp, defenders, l));
                        assert!(guards.eq([camp[0], camp[1]]));
                        // An Elite leads only a strong garrison's camp.
                        let leader = shore_class(Shore::Camp, defenders, CAMP_START);
                        assert_eq!(leader, if defenders >= 10 { 2 } else { 3 });
                        assert_eq!(shore_class(Shore::Camp, defenders, CAMP_START + 1), 3);
                        assert_eq!(shore_class(Shore::Beach, defenders, CROSSING_SLOT), 3);
                    }
                }
            }
        }
        assert_eq!(Shore::Beach.role(CROSSING_SLOT), "crossing_guard");
        assert_eq!(Shore::Camp.role(CAMP_START), "camp_guard");
        // Camp guards look back towards the trail: west and mainland-ward.
        for y in [400_f32, -400.] {
            let (sin, cos) = shore_yaw(Shore::Camp, y).sin_cos();
            assert!(cos < 0. && sin * y < 0.);
        }
    }

    #[test]
    fn area_selection_requires_one_exact_flight() {
        let deck = [338., 23., 7.5];
        let zone = guest::KitZone {
            index: 0,
            point: [287., 23., 4.],
            roles: 0,
            starts: [
                [286.5, 23., 4.],
                [287.5, 23., 4.],
                [329.5, 23., 7.5],
                [332.5, 23., 7.5],
                [335.5, 23., 7.5],
                [338.5, 23., 7.5],
                [335.5, 23., 4.03],
                [345., 23., 4.03],
                [340., 23., 4.03],
            ]
            .into_iter()
            .map(|p| (p, u16::MAX))
            .collect(),
        };
        let mut zones = vec![zone.clone()];
        assert_eq!(zone_for(deck, &zones), Ok(0));
        assert!(zone_for([338., -23., 7.5], &zones).is_err());
        assert!(zone_for([594., 23., 7.5], &zones).is_err());
        zones.push(zone);
        assert!(zone_for(deck, &zones).is_err());
        zones[0].starts[4].0[2] = 4.03;
        zones[1].starts[6].0[2] = 7.5;
        assert!(zone_for(deck, &zones).is_err());
    }
}
