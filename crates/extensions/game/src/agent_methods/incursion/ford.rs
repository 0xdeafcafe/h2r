//! A campaign guard detail on the generated Fold map. The scenario owns
//! the squad, its zone and every post. The host tracks only this visit.
use super::*;
use agent::sim::ai::{block, scenario, squads};
use guest_layout::{DatumHandle, object::DEPLETED};
use hud_kit::{IncursionObjective, IncursionTarget};
#[cfg(test)]
mod combat_tests;
mod pace;
mod post;
use pace::{Decision, Pace};

const NAME: &str = "ford_guard";
// scenario_edit::encounters::layout::POSITION_AREA. Only the original
// bank is a spawn area. Forward firing positions are for movement.
const POSITION_AREA: u32 = 0x10;

#[derive(Default)]
pub(super) struct Ford {
    epoch: Option<u64>,
    pending: Option<(PendingCall, u64)>,
    squad: u16,
    members: Vec<Guard>,
    posts: Vec<Point>,
    pace: Pace,
    reserve_until: Option<u64>,
    awarded: bool,
    error: Option<String>,
}

#[derive(Serialize)]
struct Guard {
    unit: u32,
    position: Point,
    defeated: bool,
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
            "alive": self.members.iter().filter(|g| !g.defeated).count(), "members":self.members,
            "pace":self.pace,"reserve_until":self.reserve_until,
            "overshield_awarded":self.awarded,"error":self.error}),
        )
    }

    fn begin(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) -> Result<(), String> {
        let read = |e| format!("reading Fold squad: {e:?}");
        let (row, _) = squads(m)
            .map_err(read)?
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
        self.posts = posts;
        self.squad = row.index;
        self.pending = Some((
            calls::submit(
                calls,
                Call::AiPlace {
                    squad: self.squad,
                    points: points.to_vec(),
                    team: None,
                },
            )?,
            tick,
        ));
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
        let player = body(m, None);
        if let Some((pending, since)) = &self.pending {
            let Some(answer) = pending.outcome() else {
                if tick.saturating_sub(*since) > 90 {
                    return Err("placement timed out".into());
                }
                return Ok(());
            };
            self.pending = None;
            let made = answer.map_err(|e| e.message)?;
            let opening = self.members.is_empty();
            let expected = if opening { 2 } else { 1 };
            if made["placed"] != expected {
                return Err(format!("incomplete guard detail: {made}"));
            }
            sim_state::visit_ai_units(m, false, |a| {
                if a.squad == self.squad
                    && a.team == 3
                    && !self.members.iter().any(|g| g.unit == a.unit)
                {
                    self.members.push(Guard {
                        unit: a.unit,
                        position: a.position,
                        defeated: false,
                    });
                }
            })
            .map_err(|e| format!("guard roster: {e:?}"))?;
            if self.members.len() != if opening { 2 } else { 3 } {
                return Err("guard roster did not match placement".into());
            }
            hud_kit::notify(
                0,
                if opening {
                    "Clear the two guards at the south ford."
                } else {
                    "Another guard has reached the ford."
                },
            );
        } else if self.members.is_empty() {
            if player.is_some() {
                self.begin(m, calls, tick)?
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
            self.reserve_until = None;
            self.pace.observe(tick, 0., 0., false, self.defeats());
            hud_kit::set_incursion(None);
            return Ok(());
        };
        if self.cleared() {
            self.reserve_until = None;
        } else {
            self.direct(m, calls, tick, player)?;
        }
        let cue = self.cue(player.at);
        if self.cleared() {
            player
                .body
                .set_shield(m, state::SHIELD_MAX as f32)
                .map_err(|_| "could not grant overshield")?;
            self.awarded = true;
            hud_kit::notify(0, "Ford clear. Overshield online.");
        }
        hud_kit::set_incursion(cue);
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
            .members
            .iter()
            .any(|g| !g.defeated && distance2(g.position, player.at) <= 15. * 15.);
        let shield = player.body.shield(m).map_err(|_| "missing player shield")?;
        let health = player.body.health(m).map_err(|_| "missing player health")?;
        match self
            .pace
            .observe(tick, shield, health, near, self.defeats())
        {
            Decision::Hold => {}
            Decision::Reinforce => self.reserve_until = Some(tick + 90),
            Decision::Relief => {
                self.reserve_until = None;
                player
                    .body
                    .set_shield(m, 0.6)
                    .map_err(|_| "could not restore shield")?;
                hud_kit::notify(0, "Emergency shield boost.");
            }
        }
        // A brief opening to bring in a reserve. Never force it into view
        // or carry a pending escalation into a retreat or a new injury.
        let Some(deadline) = self.reserve_until else {
            return Ok(());
        };
        if tick > deadline || !self.pace.reserve_allowed() {
            self.reserve_until = None;
            return Ok(());
        }
        let Ok(view) = m.vec3(player.body.addr + agent::sim::possess::field::LOOKING) else {
            return Ok(());
        };
        let used = [self.members[0].position, self.members[1].position];
        if let Some(at) = post::reserve(&self.posts, &used, player.at, view, |at| {
            native::clear_post(m, at).is_ok()
        }) {
            let call = Call::AiPlace {
                squad: self.squad,
                points: vec![at],
                team: None,
            };
            self.pending = Some((calls::submit(calls, call)?, tick));
            self.reserve_until = None;
        }
        Ok(())
    }

    fn cleared(&self) -> bool {
        !self.awarded
            && self.error.is_none()
            && self.pending.is_none()
            && self.members.len() >= 2
            && self.members.iter().all(|guard| guard.defeated)
    }

    fn cue(&self, origin: Point) -> Option<IncursionObjective> {
        if self.members.len() < 2 || self.error.is_some() || self.awarded {
            return None;
        }
        let mut alive = self.members.iter().filter(|g| !g.defeated);
        let target = alive.next()?.position;
        let second = alive.next().is_some();
        let marker = IncursionTarget {
            label: "South ford",
            at: target,
            metres: Some((distance2(origin, target).sqrt() * 3.048).round() as u16),
        };
        Some(IncursionObjective {
            merit: None,
            text: if second {
                "Clear the ford - 2 guards"
            } else {
                "Clear the ford - 1 guard"
            },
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
        }
        if ctx.at.phase != Phase::Gameplay
            || ctx.at.boundary != Boundary::Tick
            || f.awarded
            || f.error.is_some()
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
            ..Ford::default()
        };
        assert!(!f.cleared());
        for unit in 1..=2 {
            f.members.push(Guard {
                unit,
                position: [unit as f32, 0., 0.],
                defeated: false,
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
