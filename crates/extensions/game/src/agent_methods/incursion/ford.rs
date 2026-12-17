//! The scenario supplies native actors and surveyed bank posts. The host
//! owns only this visit and observes the game at its tick boundary.
use super::*;
use agent::sim::ai::{block, scenario, squads};
use guest_layout::{DatumHandle, object::DEPLETED};
use hud_kit::{IncursionObjective, IncursionTarget};
pub(super) mod air;
#[cfg(test)]
mod combat_tests;
mod director;
pub(super) mod pace;
pub(super) mod pod;
mod post;
mod reveal;
pub(super) mod waves;
use air::{Air, Craft};
use pace::{Decision, Pace, Tier};
use waves::{Troop, WAVES, Wave};

const NAME: &str = "ford_guard";
const POSITION_AREA: u32 = 0x10; // scenario_edit::encounters::layout::POSITION_AREA

struct Placement {
    call: PendingCall,
    since: u64,
    squad: u16,
    troop: Troop,
    count: usize,
}

#[derive(Default)]
pub(super) struct Ford {
    epoch: Option<u64>,
    pending: Option<Placement>,
    squad: u16,
    grunts: Option<u16>,
    members: Vec<Guard>,
    posts: Vec<Point>,
    pace: Pace,
    wave: Option<Wave>,
    delivered: u8,
    air: Air,
    flyby: bool,
    supply: Option<Point>,
    released: bool,
    pod: pod::Pod,
    pickup_until: Option<u64>,
    flight_errors: Vec<String>,
    director: director::Director,
    reveal: reveal::Reveal,
    awarded: bool,
    error: Option<String>,
}

#[derive(Serialize)]
struct Guard {
    unit: u32,
    position: Point,
    defeated: bool,
    troop: Troop,
    wave: u8,
}

impl Ford {
    fn phase(&self) -> &'static str {
        if self.error.is_some() {
            "failed"
        } else if self.awarded {
            "complete"
        } else if self.pending.is_some() {
            "placing"
        } else if self.members.is_empty() {
            "waiting"
        } else if self.wave.is_some() {
            "reinforcing"
        } else {
            "active"
        }
    }
    pub(super) fn status(&self, epoch: u64, index: u32) -> Result<Value, RpcError> {
        if self.epoch != Some(epoch) || index != 1 {
            return Err(invalid("expected the current Fold epoch and index 1"));
        }
        Ok(
            json!({"epoch":epoch,"index":index,"activity":"sweep","squad":NAME,"phase":self.phase(),
            "alive": self.members.len()-self.defeats(), "members":self.members,
            "pace":self.pace,"wave":self.wave,"waves_delivered":self.delivered,"waves_total":WAVES,
            "grunt_squad":self.grunts,"air":self.air.view(),"air_errors":self.flight_errors,
            "supply":self.pod.view(),"next_site":self.director.view(),
            "reveal":self.reveal.view(),
            "overshield_awarded":self.awarded,"error":self.error}),
        )
    }

    fn begin(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) -> Result<(), String> {
        let read = |e| format!("reading Fold squad: {e:?}");
        let roster = squads(m).map_err(read)?;
        self.grunts = roster
            .iter()
            .find(|(s, tag)| {
                s.name == "ford_grunts"
                    && tag.is_some()
                    && s.actors == 0
                    && s.team == 3
                    && s.starts > 0
            })
            .map(|(s, _)| s.index);
        let (row, _) = roster
            .into_iter()
            .find(|(s, _)| s.name == NAME)
            .ok_or("missing scenario guard detail")?;
        if row.actors != 0 || row.starts == 0 || row.team != 3 {
            return Err("expected an unused Covenant squad with a start".into());
        }
        let scnr = m.u32(guest_layout::points::SCENARIO.base).map_err(read)?;
        let squad = *block(m, scnr, scenario::SQUADS)
            .map_err(read)?
            .get(usize::from(row.index))
            .ok_or("missing guard squad")?;
        let zone = m.u16(squad + 0x38).map_err(read)?;
        let zones = block(m, scnr, (0x168, 0x38)).map_err(read)?;
        let z = *zones.get(usize::from(zone)).ok_or("guard zone missing")?;
        let mut posts = Vec::new();
        for p in block(m, z, (0x28, 0x20)).map_err(read)? {
            if m.u16(p + POSITION_AREA).map_err(read)? == 0 {
                posts.push(m.vec3(p).map_err(read)?);
            }
        }
        let points = pair(&posts).ok_or("need two separated guard posts")?;
        posts.retain(|p| p.iter().all(|v| v.is_finite() && v.abs() < 1e4));
        self.posts = posts;
        self.squad = row.index;
        self.place(calls, tick, Troop::Elite, points.to_vec())
    }

    fn place(
        &mut self,
        calls: &Shared,
        tick: u64,
        troop: Troop,
        points: Vec<Point>,
    ) -> Result<(), String> {
        let squad = match troop {
            Troop::Elite => self.squad,
            Troop::Grunt => self.grunts.ok_or("missing Grunt squad")?,
        };
        self.pending = Some(Placement {
            since: tick,
            squad,
            troop,
            count: points.len(),
            call: calls::submit(
                calls,
                Call::AiPlace {
                    squad,
                    points,
                    team: None,
                },
            )?,
        });
        Ok(())
    }

    fn receive(&mut self, m: &dyn GuestMemory, tick: u64) -> Result<(), String> {
        let Some(p) = &self.pending else {
            return Ok(());
        };
        let Some(answer) = p.call.outcome() else {
            if tick.saturating_sub(p.since) > 90 {
                return Err("placement timed out".into());
            }
            return Ok(());
        };
        let made = answer.map_err(|e| e.message)?;
        if made["placed"] != p.count {
            return Err(format!("incomplete guard detail: {made}"));
        }
        let before = self.members.len();
        let wave = self.wave.as_ref().map_or(0, |w| w.number);
        sim_state::visit_ai_units(m, false, |a| {
            if a.squad == p.squad && a.team == 3 && !self.members.iter().any(|g| g.unit == a.unit) {
                self.members.push(Guard {
                    unit: a.unit,
                    position: a.position,
                    defeated: false,
                    troop: p.troop,
                    wave,
                });
            }
        })
        .map_err(|e| format!("guard roster: {e:?}"))?;
        if self.members.len() != before + p.count {
            return Err("guard roster did not match placement".into());
        }
        self.pending = None;
        if before == 0 {
            hud_kit::notify(
                0,
                if self.grunts.is_some() {
                    "Drop site. Watch the far bank across the ford."
                } else {
                    "South ford. Watch the far bank."
                },
            );
        } else if let Some(w) = &self.wave
            && w.next(self.grunts.is_some()).is_none()
        {
            self.delivered = w.number;
            self.wave = None;
        }
        Ok(())
    }

    fn advance(
        &mut self,
        m: &mut dyn GuestMemory,
        calls: &Shared,
        tick: u64,
    ) -> Result<(), String> {
        let view = agent_glue::session_view(m).settle();
        if !view.writes || !solo(m, &view) || agent_glue::remote_live_game(m) {
            return Err("Fold requires a private solo session".into());
        }
        if let Err(e) = self.air.advance(m, calls, tick) {
            self.flight_errors.push(e);
        }
        if self.error.is_some() {
            return Ok(());
        }
        let player = body(m, None);
        self.receive(m, tick)?;
        if self.members.is_empty() {
            if self.pending.is_none() && player.is_some() {
                self.begin(m, calls, tick)?;
            }
            return Ok(());
        }
        for guard in self.members.iter_mut().filter(|g| !g.defeated) {
            let Some((objects::BIPED, unit)) =
                objects::get(m, DatumHandle(guard.unit)).map_err(|e| format!("guard: {e:?}"))?
            else {
                return Err("lost a guard without a confirmed defeat".into());
            };
            guard.defeated = unit
                .damage_flags(m)
                .map_err(|e| format!("guard vitality: {e:?}"))?
                & DEPLETED
                != 0;
            if !guard.defeated {
                guard.position = unit
                    .position(m)
                    .map_err(|e| format!("guard position: {e:?}"))?
            }
        }
        let Some(player) = player else {
            if self.pace.observe(tick, 0., 0., false, self.defeats()) == Decision::Reinforce {
                self.wave = Some(Wave::new(1, tick, Tier::Easy));
            }
            hud_kit::set_incursion(None);
            return Ok(());
        };
        if !self.awarded {
            self.direct(m, calls, tick, player)?;
            if self.cleared() {
                player
                    .body
                    .set_shield(m, state::SHIELD_MAX as f32)
                    .map_err(|_| "could not grant overshield")?;
                self.awarded = true;
                hud_kit::notify(0, "Ford clear. Overshield online.");
            }
        }
        let forward = m
            .vec3(player.body.addr + agent::sim::possess::field::LOOKING)
            .unwrap_or([0.; 3]);
        self.director
            .observe(tick, player.at, forward, self.pace.tier(), 73, self.awarded);
        // Stream the chosen bank on approach, even if the player bypasses the ford.
        let approaching = self.grunts.is_some() && self.director.within_range(player.at);
        let site = self.director.site().filter(|_| approaching);
        self.reveal.advance(m, calls, tick, site);
        if self.awarded && self.pace.earned() {
            self.reward(m, calls, tick, player.at);
        }
        hud_kit::set_incursion(self.cue(player.at));
        Ok(())
    }

    fn defeats(&self) -> usize {
        self.members.iter().filter(|g| g.defeated).count()
    }

    fn direct(
        &mut self,
        m: &mut dyn GuestMemory,
        calls: &Shared,
        tick: u64,
        player: Body,
    ) -> Result<(), String> {
        let near = self
            .posts
            .iter()
            .any(|&p| distance2(p, player.at) <= 15. * 15.)
            || self
                .members
                .iter()
                .any(|g| !g.defeated && distance2(g.position, player.at) <= 15. * 15.);
        let shield = player.body.shield(m).map_err(|_| "missing player shield")?;
        let health = player.body.health(m).map_err(|_| "missing player health")?;
        let defeats = self.defeats();
        let decision = self.pace.observe(tick, shield, health, near, defeats);
        let tier = self.pace.tier();
        if !self.flyby {
            self.flyby = true;
            if let Err(e) = self.air.start(m, Craft::Banshee, self.posts[0], tick) {
                self.flight_errors.push(e);
            }
        }
        if decision == Decision::Relief && !self.cleared() {
            player
                .body
                .set_shield(m, 0.6)
                .map_err(|_| "could not restore shield")?;
            hud_kit::notify(0, "Emergency shield boost.");
        }
        if self.pending.is_some() {
            return Ok(());
        }
        if self.wave.is_none()
            && self.delivered < WAVES
            && (decision == Decision::Reinforce
                || (self.delivered > 0
                    && self.members.len() - defeats <= 1
                    && self
                        .members
                        .iter()
                        .any(|g| g.wave == self.delivered && g.defeated)))
        {
            self.wave = Some(Wave::new(self.delivered + 1, tick, tier));
        }
        let Some(w) = &mut self.wave else {
            return Ok(());
        };
        w.adapt(tier);
        if !w.launched {
            if tick < w.launch_at || self.air.busy() {
                return Ok(());
            }
            w.launched = true;
            if let Err(e) = self.air.start(m, Craft::Phantom, self.posts[0], tick) {
                self.flight_errors.push(e);
                w.grounded = true;
            }
            hud_kit::notify(
                0,
                if w.grounded {
                    "Reinforcements on the bank."
                } else {
                    "Phantom inbound."
                },
            );
        }
        if !w.landed {
            if self.air.overhead() {
                w.landed = true;
            } else if self.air.busy() {
                return Ok(());
            } else {
                w.grounded = true;
                w.landed = true;
            }
        }
        if tick < w.next_at || (self.air.busy() && !self.air.overhead()) {
            return Ok(());
        }
        let Some(troop) = w.next(self.grunts.is_some()) else {
            return Ok(());
        };
        let Some(mut at) = post::landing(&self.posts, player.at, w.last_post, |p| {
            native::clear_drop(m, p).is_ok()
        }) else {
            return Ok(());
        };
        w.deployed(tick, at);
        // Keep the drop close to the surveyed firing surface so the actor
        // can acquire the navigation sector when its feet touch down.
        if self.air.overhead() {
            at[2] += 1.25;
        }
        self.place(calls, tick, troop, vec![at])
    }

    fn reward(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64, player: Point) {
        if let Err(e) = self.pod.advance(m, calls, tick) {
            self.flight_errors.push(e);
        }
        if self.pod.weapon().is_some() && self.pickup_until.is_none() {
            self.pickup_until = Some(tick + 450);
            hud_kit::notify(0, "Weapon pod down. Battle rifle available.");
        }
        if self.pickup_until.is_some_and(|until| tick > until) {
            self.pickup_until = Some(0);
        }
        if self.released {
            return;
        }
        if self.supply.is_none() {
            if self.air.busy() {
                return;
            }
            let Some(at) = post::landing(&self.posts, player, None, |p| {
                (-14.0..=-10.).contains(&p[1]) && native::clear_drop(m, p).is_ok()
            }) else {
                return;
            };
            self.supply = Some(at);
            if let Err(e) = self.air.start(m, Craft::Pelican, at, tick) {
                self.flight_errors.push(e);
            } else {
                hud_kit::notify(0, "Pelican inbound with a weapon pod.");
                return;
            }
        }
        if self.air.overhead() || !self.air.busy() {
            self.released = true;
            if let Err(e) = self.pod.start(m, calls, self.supply.unwrap(), tick) {
                self.flight_errors.push(e);
            }
        }
    }

    fn cleared(&self) -> bool {
        !self.awarded
            && self.error.is_none()
            && self.pending.is_none()
            && self.wave.is_none()
            && self.delivered == WAVES
            && self.members.len() >= 2
            && self.members.iter().all(|guard| guard.defeated)
    }

    fn cue(&self, origin: Point) -> Option<IncursionObjective> {
        if self.members.len() < 2 || self.error.is_some() {
            return None;
        }
        let alive = self.members.len() - self.defeats();
        let (target, label, text) = if self.awarded {
            if self.pickup_until.unwrap_or(0) == 0 {
                return None;
            }
            (self.pod.weapon()?, "Weapon pod", "Battle rifle delivered")
        } else if alive == 0 {
            (
                *self.posts.first()?,
                "South ford",
                if self.air.overhead() {
                    "Reinforcements landing"
                } else {
                    "Reinforcements inbound"
                },
            )
        } else {
            let target = self
                .members
                .iter()
                .filter(|g| !g.defeated)
                .min_by(|a, b| {
                    distance2(origin, a.position).total_cmp(&distance2(origin, b.position))
                })?
                .position;
            (
                target,
                "South ford",
                match alive {
                    1 => "Clear the ford - 1 guard",
                    2 => "Clear the ford - 2 guards",
                    _ => "Clear the ford - 3 guards",
                },
            )
        };
        let marker = IncursionTarget {
            label,
            at: target,
            metres: Some((distance2(origin, target).sqrt() * 3.048).round() as u16),
        };
        Some(IncursionObjective {
            merit: None,
            text,
            targets: [Some(marker), None],
            capture: None,
        })
    }
}
fn pair(posts: &[Point]) -> Option<[Point; 2]> {
    let valid = |p: &Point| p.iter().all(|x| x.is_finite() && x.abs() < 1e4);
    // Do not run a quadratic search over an arbitrary campaign zone.
    if posts.len() > 64 {
        return None;
    }
    let mut best = None;
    let mut spacing = 1.;
    for (i, &a) in posts.iter().enumerate() {
        for &b in &posts[..i] {
            let d = distance2(a, b);
            if valid(&a) && valid(&b) && d > spacing {
                best = Some([b, a]);
                spacing = d;
            }
        }
    }
    best
}

pub(super) fn matches(at: &agent_proto::At) -> bool {
    at.map.as_deref() == Some("incursion_fold_cascade") && at.mode.as_deref() == Some("campaign")
}

pub(super) fn install(agent: &Agent, calls: Shared) -> Arc<Mutex<Ford>> {
    let state = Arc::new(Mutex::new(Ford::default()));
    let tick_state = state.clone();
    agent.add_ticker("incursion.ford", move |ctx| {
        let mut f = tick_state.lock().unwrap_or_else(|e| e.into_inner());
        if !matches(&ctx.at) || f.epoch != Some(ctx.edit_epoch()) {
            if f.epoch.is_some() {
                hud_kit::set_incursion(None);
                *f = Ford::default();
            }
            if !matches(&ctx.at) {
                return;
            }
            f.epoch = Some(ctx.edit_epoch());
            f.air.bind(ctx.edit_epoch_guard());
        }
        if ctx.at.phase != Phase::Gameplay
            || ctx.at.boundary != Boundary::Tick
            || (f.error.is_some() && !f.air.busy())
        {
            return;
        }
        let tick = ctx.at.ticks;
        if let Err(e) = ctx.with_guest(|m| f.advance(m, &calls, tick).map_err(unavailable)) {
            f.pending = None;
            f.error = Some(e.message);
            hud_kit::set_incursion(None);
            hud_kit::notify(0, "Ford encounter unavailable.");
        }
    });
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_uses_the_zone_and_skips_coincident_points() {
        let a = [0.; 3];
        let b = [0., 3., 1.];
        assert_eq!(pair(&[a, a]), None);
        assert_eq!(pair(&[a, [0., 1., 0.], b, [f32::NAN; 3]]), Some([a, b]));
    }

    #[test]
    fn only_a_verified_clear_pays_once() {
        let mut f = Ford {
            epoch: Some(9),
            delivered: WAVES,
            ..Ford::default()
        };
        assert!(!f.cleared());
        for unit in 1..=2 {
            f.members.push(Guard {
                unit,
                position: [unit as f32, 0., 0.],
                defeated: false,
                troop: Troop::Elite,
                wave: 0,
            });
        }
        assert!(f.status(8, 1).is_err());
        assert!(f.status(9, 2).is_err());
        assert_eq!(f.status(9, 1).unwrap()["alive"], 2);
        f.members[0].defeated = true;
        assert!(!f.cleared());
        assert_eq!(f.cue([0.; 3]).unwrap().targets[0].unwrap().at, [2., 0., 0.]);
        f.members[1].defeated = true;
        assert!(f.cleared());
        assert!(f.cue([0.; 3]).is_none());
        f.members.push(Guard {
            unit: 3,
            position: [5., 0., 0.],
            defeated: false,
            troop: Troop::Elite,
            wave: 1,
        });
        assert!(!f.cleared());
        assert_eq!(f.status(9, 1).unwrap()["alive"], 1);
        assert_eq!(f.cue([0.; 3]).unwrap().targets[0].unwrap().at, [5., 0., 0.]);
        f.members[2].defeated = true;
        assert!(f.cleared());
        f.awarded = true;
        assert!(!f.cleared());
        assert_eq!(f.phase(), "complete");
    }
}
