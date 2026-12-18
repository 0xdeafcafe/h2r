//! The run's finish line. Studio offers one extraction per epoch on a
//! checked spot of the last place. The starter's Pelican flight holds over
//! it until the player boards or reaches the pickup zone. Then Studio's
//! Merit summary replaces every Incursion marker until the map changes.
use super::*;
use flyover::{FlightOwner, Pass};

const METHOD: &str = "incursion.extraction";
const SUMMARY: &str = "incursion.summary";
const RUN: &str = "incursion.run";
/// Horizontal reach under the hover that ends the run without boarding.
pub(super) const ZONE: f32 = 6.;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    epoch: u64,
    at: Point,
    dir: i8,
}

impl Request {
    // The route keeps both ends inside the play volume (flyover::route).
    fn check(&self) -> Result<(), RpcError> {
        let [x, y, z] = self.at;
        if !matches!(self.dir, -1 | 1) {
            return Err(invalid("extraction direction must be 1 or -1"));
        }
        if !self.at.iter().all(|v| v.is_finite())
            || !(0.0..=1280.0).contains(&x)
            || y.abs() > 160.
            || !(-8.0..=40.0).contains(&z)
        {
            return Err(invalid("extraction spot outside the Incursion route"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Leg {
    index: u32,
    merit: i32,
    objective: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    epoch: u64,
    #[serde(default)]
    seed: Option<u32>,
    merit: i32,
    destinations: Vec<Leg>,
    objectives: u32,
    deaths: u32,
    seconds: u32,
}

impl Summary {
    fn hud(self) -> Result<hud_kit::IncursionSummary, RpcError> {
        if self.destinations.len() > 16 || self.destinations.iter().any(|d| !(1..=64).contains(&d.index)) {
            return Err(invalid("expected up to 16 destinations numbered from 1"));
        }
        Ok(hud_kit::IncursionSummary {
            seed: self.seed,
            merit: self.merit,
            legs: self
                .destinations
                .into_iter()
                .map(|d| hud_kit::IncursionLeg { index: d.index, merit: d.merit, objective: d.objective })
                .collect(),
            objectives: self.objectives,
            deaths: self.deaths,
            seconds: self.seconds,
        })
    }
}

#[derive(Clone)]
struct Owner {
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    team: u8,
}

impl FlightOwner for Owner {
    fn cancelled(&self) -> bool {
        !(self.current)()
    }

    fn authorize_flight(&self, m: &dyn GuestMemory, _: bool) -> Result<(), String> {
        if self.cancelled() || local_team(m)? != self.team {
            return Err("extraction flight lost its private map or team".into());
        }
        Ok(())
    }
}

struct Extraction {
    at: Point,
    owner: Owner,
    flight: Option<Pass>,
    // No transport: the zone alone ends the run.
    reason: Option<&'static str>,
    departed: bool,
    extracted: Option<(u64, &'static str)>,
    error: Option<String>,
}

/// How the player finished: boarding the held transport, or standing in
/// the zone under it. Without a flight, or after it failed, the zone counts.
fn reached(at: Point, player: Point, boarded: bool, hovering: bool) -> Option<&'static str> {
    if boarded {
        Some("boarded")
    } else if hovering && within(player, at, ZONE) {
        Some("zone")
    } else {
        None
    }
}

impl Extraction {
    fn waiting(&self) -> bool {
        self.flight.is_none() || self.error.is_some() || self.departed
            || self.flight.as_ref().is_some_and(|f| f.station().is_some())
    }

    fn check(&self, m: &dyn GuestMemory) -> Option<&'static str> {
        let player = body(m, None)?;
        let station = self.flight.as_ref().and_then(Pass::station);
        let boarded = station.is_some_and(|s| {
            player.body.parent(m).ok().flatten().is_some_and(|p| p.raw() == s.id)
        });
        reached(self.at, player.at, boarded, self.waiting())
    }

    fn marker(&self, m: &dyn GuestMemory) -> Option<hud_kit::IncursionObjective> {
        if self.extracted.is_some() {
            return None;
        }
        let player = body(m, None)?;
        let pelican = self.flight.as_ref().and_then(|f| f.incoming_pelican(m));
        let target = pelican.map_or(("Extraction", self.at), |at| ("Pelican", at));
        Some(crate::objective_hud::incursion(
            "Extraction. Reach the Pelican to end the run.",
            Some(player.at),
            target,
            None,
            None,
        ))
    }

    fn view(&self, epoch: u64) -> Value {
        json!({"accepted":true, "epoch":epoch, "at":self.at, "zone":ZONE,
            "flight":self.flight.as_ref().map(Pass::view), "reason":self.reason,
            "departed":self.departed, "error":self.error,
            "extracted":self.extracted.is_some(),
            "extracted_tick":self.extracted.map(|(t, _)| t),
            "how":self.extracted.map(|(_, how)| how)})
    }

    fn advance(&mut self, m: &dyn GuestMemory, calls: &Shared, tick: u64) {
        if let Some(flight) = &mut self.flight
            && !self.departed
        {
            match flight.advance(m, &self.owner, calls, tick, Some(self.at)) {
                Ok(done) => self.departed = done,
                Err(reason) => {
                    self.error = Some(reason);
                    self.departed = true;
                }
            }
        }
        if self.extracted.is_none()
            && let Some(how) = self.check(m)
        {
            self.extracted = Some((tick, how));
            if let Some(flight) = &mut self.flight {
                flight.release();
            }
        }
    }
}

#[derive(Default)]
struct Run {
    epoch: Option<u64>,
    extraction: Option<Extraction>,
}

impl Run {
    // Every piece of a run belongs to one map epoch.
    fn reset(&mut self, epoch: Option<u64>) {
        if self.epoch != epoch {
            *self = Self { epoch, extraction: None };
            hud_kit::set_incursion_seed(None);
            hud_kit::set_incursion_summary(None);
            hud_kit::set_incursion_extraction(None);
            #[cfg(feature = "gpu")]
            crate::native_objects_glue::set_opening_formation(None, None);
        }
    }
}

fn current(ctx: &GameCtx, epoch: u64) -> Result<(), RpcError> {
    if epoch != ctx.edit_epoch() || !is_incursion(ctx.at.map.as_deref()) {
        return Err(unavailable("expected the current Incursion epoch"));
    }
    Ok(())
}

fn lock(s: &Mutex<Run>) -> std::sync::MutexGuard<'_, Run> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in super::super) fn install(agent: &Agent, calls: Shared) {
    let state = Arc::new(Mutex::new(Run::default()));

    let run = state.clone();
    agent.add_game_method(RUN, Access::Act, move |params, ctx| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Seed {
            epoch: u64,
            seed: u32,
        }
        let q: Seed = serde_json::from_value(params).map_err(|e| invalid(format!("{RUN}: {e}")))?;
        current(ctx, q.epoch)?;
        lock(&run).reset(Some(q.epoch));
        hud_kit::set_incursion_seed(Some(q.seed));
        Ok(json!({"epoch":q.epoch, "seed":q.seed}))
    });

    let start = state.clone();
    agent.refuse_while_loading(METHOD);
    agent.add_game_method(METHOD, Access::Act, move |params, ctx| {
        let req: Request = serde_json::from_value(params).map_err(|e| invalid(format!("{METHOD}: {e}")))?;
        req.check()?;
        if req.epoch != ctx.edit_epoch()
            || !is_incursion(ctx.at.map.as_deref())
            || ctx.at.boundary != Boundary::Tick
            || ctx.at.phase != Phase::Gameplay
            || ctx.at.paused
        {
            return Err(unavailable("requires the current unpaused Incursion gameplay tick"));
        }
        let team = ctx.read_guest(local_team)?.map_err(unavailable)?;
        let mut run = lock(&start);
        run.reset(Some(req.epoch));
        if let Some(active) = &run.extraction {
            return Ok(active.view(req.epoch));
        }
        let flight = ctx.read_guest(|m| Pass::pickup(m, req.at, req.dir))?;
        let extraction = Extraction {
            at: req.at,
            owner: Owner { current: Arc::new(ctx.edit_epoch_guard()), team },
            reason: flight.is_none().then_some("no transport or clear approach; the zone ends the run"),
            flight,
            departed: false,
            extracted: None,
            error: None,
        };
        let view = extraction.view(req.epoch);
        run.extraction = Some(extraction);
        Ok(view)
    });

    let status = state.clone();
    agent.add_game_method("incursion.extraction.status", Access::Read, move |params, ctx| {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Query {
            epoch: u64,
        }
        let q: Query = serde_json::from_value(params).map_err(|e| invalid(e.to_string()))?;
        current(ctx, q.epoch)?;
        let run = lock(&status);
        let mut reply = run
            .extraction
            .as_ref()
            .filter(|_| run.epoch == Some(q.epoch))
            .map_or_else(|| json!({"epoch":q.epoch,"accepted":false}), |e| e.view(q.epoch));
        // The seed line the pause screen draws now, if any.
        reply["seed_line"] = json!(hud_kit::incursion_paused_seed());
        Ok(reply)
    });

    let summary = state.clone();
    agent.add_game_method(SUMMARY, Access::Act, move |params, ctx| {
        let s: Summary = serde_json::from_value(params).map_err(|e| invalid(format!("{SUMMARY}: {e}")))?;
        current(ctx, s.epoch)?;
        let run = lock(&summary);
        if run.epoch != Some(s.epoch) || !run.extraction.as_ref().is_some_and(|e| e.extracted.is_some()) {
            return Err(unavailable("the summary follows an extraction"));
        }
        let hud = s.hud()?;
        let lines = hud.lines();
        hud_kit::set_incursion_extraction(None);
        hud_kit::set_incursion_summary(Some(hud));
        Ok(json!({"shown":true, "lines":lines}))
    });

    agent.add_ticker(METHOD, move |ctx| {
        let mut run = lock(&state);
        if !is_incursion(ctx.at.map.as_deref()) {
            run.reset(None);
            hud_kit::set_incursion_paused(false);
            return;
        }
        if run.epoch.is_some_and(|e| e != ctx.edit_epoch()) {
            run.reset(None);
        }
        // Multiplayer play never pauses: the seed line follows GAME MENU
        // (any menu that owns the screen), or a campaign pause.
        // Between ticks the guest may be unreadable: keep the last answer.
        match ctx.read_guest(|m| game_core::ui_audit::pointed(m).is_some()) {
            Ok(menu) => hud_kit::set_incursion_paused(ctx.at.paused || menu),
            Err(_) if ctx.at.paused => hud_kit::set_incursion_paused(true),
            Err(_) => {}
        }
        let Some(e) = run.extraction.as_mut() else { return };
        if ctx.at.phase != Phase::Gameplay || ctx.at.boundary != Boundary::Tick || ctx.at.paused {
            return;
        }
        let tick = ctx.at.ticks;
        let marker = ctx
            .read_guest(|m| {
                e.advance(m, &calls, tick);
                e.marker(m)
            })
            .unwrap_or_else(|err| {
                e.error = Some(err.message);
                None
            });
        if hud_kit::incursion_summary().is_none() {
            hud_kit::set_incursion_extraction(marker);
        }
        #[cfg(feature = "gpu")]
        crate::native_objects_glue::set_opening_formation(
            e.flight.as_ref().filter(|_| !e.departed && e.error.is_none()).and_then(|f| f.formation(tick as u32)),
            None,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_spot_on_the_route_and_a_crossing_direction_can_hold_a_pickup() {
        let ok = |at: Point, dir| Request { epoch: 1, at, dir }.check().is_ok();
        assert!(ok([1216., 0., 4.], 1));
        assert!(ok([1216., -12., 4.], -1));
        assert!(!ok([1216., 0., 4.], 0));
        for at in [[1300., 0., 4.], [-1., 0., 4.], [600., 200., 4.], [600., 0., 60.], [f32::NAN, 0., 4.]] {
            assert!(!ok(at, 1), "{at:?}");
        }
        assert!(
            serde_json::from_value::<Request>(json!({"epoch":1,"at":[1.,2.,3.],"dir":1,"radius":9}))
                .is_err()
        );
    }

    #[test]
    fn boarding_ends_the_run_anywhere_and_the_zone_only_under_a_waiting_pickup() {
        let at = [1216., 0., 4.];
        assert_eq!(reached(at, [1300., 0., 30.], true, false), Some("boarded"));
        assert_eq!(reached(at, [1220., 3., 4.5], false, true), Some("zone"));
        // Still inbound: wait under the marker.
        assert_eq!(reached(at, [1220., 3., 4.5], false, false), None);
        assert_eq!(reached(at, [1216. + ZONE + 0.5, 0., 4.], false, true), None);
        assert_eq!(reached(at, [1216., 0., 9.], false, true), None);
    }

    #[test]
    fn a_summary_needs_numbered_destinations() {
        let summary = |destinations| {
            serde_json::from_value::<Summary>(json!({"epoch":3,"seed":42,"merit":600,
                "destinations":destinations,"objectives":2,"deaths":0,"seconds":61}))
            .unwrap()
            .hud()
        };
        let hud = summary(json!([{"index":1,"merit":300,"objective":true},
            {"index":4,"merit":300,"objective":true}]))
        .unwrap();
        assert_eq!(hud.legs.len(), 2);
        assert_eq!(hud.lines()[1], "600 Merit");
        assert!(summary(json!([{"index":0,"merit":0,"objective":false}])).is_err());
        assert!(
            serde_json::from_value::<Summary>(json!({"epoch":3,"merit":0,"destinations":[],
                "objectives":0,"deaths":0,"seconds":0,"bonus":1}))
            .is_err()
        );
    }
}
