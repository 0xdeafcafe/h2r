//! The game worker is the sole writer. No Rush calls and no shared locks
//! held across geometry work, game waits, or publication.
use super::{
    Config, Shared,
    gate::{Action, Decision, Plan},
    place::{self, MAX_INDEX, Place},
    watch::{Watch, remember},
};
use crate::director::{
    expedition::{
        driver::{self, Sample},
        publish::publish,
    },
    obs::GameLink,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::mpsc::SyncSender};

const ENCOUNTER: &str = "incursion.encounter";
const STATUS: &str = "incursion.status";

struct Prepared {
    place: Place,
    plan: Plan,
    source: &'static str,
    decision: Option<u64>,
}

impl Prepared {
    fn spare(index: u32) -> Result<Option<Self>, String> {
        if index > MAX_INDEX {
            return Ok(None);
        }
        let plan = Plan::default();
        let place = place::build(index, &plan.design)?;
        Ok(Some(Self {
            place,
            plan,
            source: "fallback",
            decision: None,
        }))
    }
}

struct Run {
    epoch: u64,
    revision: u64,
    index: u32,
    place: Place,
    current: Option<Plan>,
    pending: Option<Prepared>,
    spare: Option<Prepared>,
    encounter: Value,
    watch: Watch,
    recent: VecDeque<Value>,
}

impl Run {
    fn new(epoch: u64) -> Result<Self, String> {
        Ok(Self {
            epoch,
            revision: 0,
            index: 0,
            place: place::canyon()?,
            current: None,
            pending: None,
            spare: Prepared::spare(1)?,
            encounter: Value::Null,
            watch: Watch::default(),
            recent: VecDeque::new(),
        })
    }

    fn live(&self) -> bool {
        self.index > 0 && !self.encounter.is_null() && self.encounter["phase"] != "bypass"
    }

    fn can_redirect(&self) -> bool {
        self.live()
            && self.encounter["objective_complete"] == false
            && self.encounter["alive"].as_u64().is_some_and(|n| n > 0)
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
        self.watch.sample(sample, zone);
        let id = self.watch.sequence;
        let tick = sample.tick;
        let pending = self.pending.as_ref().map(|p| {
            let mut value = json!(p.plan);
            value["decision"] = json!(p.decision);
            value["source"] = json!(p.source);
            value
        });
        let obs = json!({
            "run":config.run_id,"epoch":self.epoch,"revision":self.revision,
            "observation":id,"tick":tick,"index":self.index,"observe_only":config.observe_only,
            "player":{"position":sample.pos,"in_vehicle":sample.in_vehicle,"dead":sample.dead,"zone":zone},
            "place":if config.observe_only {json!("pad")} else if self.index == 0 {json!("canyon")}
                else {self.place.report["design"].clone()},
            "current":self.current,"encounter":self.encounter,
            "anchors":(!config.observe_only).then(||json!({
                "entry":self.place.entry,"yard":self.place.yard,"deck_or_rim":self.place.deck,
                "exit":self.place.exit,"forward":"+x","north":"+y"
            })),
            "pending":pending,"can_plan":self.index<MAX_INDEX,"can_redirect":self.can_redirect(),
            "gate":{"ready":!self.live() || self.encounter["objective_complete"]==true,
                "terminal":self.index==MAX_INDEX,
                "distance":sample.pos.filter(|_|!config.observe_only).map(|p|(self.place.reveal_x-p[0]).max(0.).round())},
            "events":self.watch.events,"route":self.watch.route,"recent":self.recent,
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
        state.gate.observe(id, self.revision, tick);
        state.record(json!({"kind":"obs","obs":obs}));
        if self.watch.due(tick, config.scripted) {
            state.push = Some(obs.clone());
            let _ = tx.try_send(());
        }
        state.observation = obs;
    }

    fn act(
        &mut self,
        link: &mut dyn GameLink,
        decision: &Decision,
        tick: u64,
    ) -> Result<Value, String> {
        decision.fresh(self.revision, tick)?;
        match &decision.request.action {
            Action::Plan(plan) => {
                let place = place::build(self.index + 1, &plan.design)?;
                // Keep the last good plan on every failure.
                let supersedes = self
                    .pending
                    .replace(Prepared {
                        place,
                        plan: plan.clone(),
                        source: decision.source,
                        decision: Some(decision.id),
                    })
                    .and_then(|p| p.decision);
                self.revision += 1;
                Ok(json!({"action":"plan","supersedes":supersedes,"destination":self.index+1}))
            }
            Action::Redirect { target } => {
                if !self.can_redirect() {
                    return Err("encounter no longer accepts orders".into());
                }
                if self.encounter["target"] == json!(target) {
                    return Err("patrol already has this destination".into());
                }
                self.encounter = link.call(
                    ENCOUNTER,
                    json!({"action":"redirect","epoch":self.epoch,
                    "index":self.index,"target":target}),
                )?;
                self.revision += 1;
                self.watch.event(tick, "squad_redirected");
                Ok(json!({"action":"redirect","target":target}))
            }
            Action::Wait {} => Ok(json!({"action":"wait"})),
        }
    }

    fn accept(&mut self, link: &mut dyn GameLink, shared: &Shared, tick: u64) {
        let decision = shared.lock().unwrap().gate.queued.take();
        if let Some(d) = decision {
            let outcome = self.act(link, &d, tick);
            let row = json!({"kind":"apply","tick":tick,"decision":d.id,"source":d.source,
                "reason":d.request.reason,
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
            self.encounter = json!({"phase":"bypass","error":status["error"],
                "objective_complete":earned,"host_phase":status["phase"]});
            return Ok(());
        }
        if status["objective_complete"] == true && self.encounter["objective_complete"] != true {
            self.watch.event(tick, "objective_complete");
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

    fn reveal(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        tick: u64,
    ) -> Result<(), String> {
        let index = self.index + 1;
        // Reserve another checked continuation BEFORE opening this exit.
        let spare = Prepared::spare(index + 1)?;
        let publish_next = |game: &mut dyn GameLink, next: &Prepared| {
            publish(
                game,
                self.epoch,
                &next.place.patches,
                &next.place.instances,
                &[],
                &self.place.gate,
            )
        };
        let backup = self.spare.take().ok_or("no checked continuation")?;
        if !shared.lock().unwrap().active() {
            return Ok(());
        }
        let (next, counts) = if let Some(proposal) = self.pending.take() {
            match publish_next(link, &proposal) {
                Ok(counts) => (proposal, counts),
                Err(error) => {
                    // A lost acknowledgement is not proof of rejection.
                    // Never replace terrain that might already be visible.
                    let ground = link.call("world.patches", json!({}))?;
                    let rows = ground["patches"].as_array().ok_or("missing patch list")?;
                    if rows.iter().any(|p| {
                        proposal
                            .place
                            .patches
                            .iter()
                            .any(|q| p["at"] == json!(q.at))
                    }) {
                        return Err(format!("cannot confirm region commit: {error}"));
                    }
                    shared
                        .lock()
                        .unwrap()
                        .record(json!({"kind":"publish_error","tick":tick,
                        "decision":proposal.decision,"error":error}));
                    let counts = publish_next(link, &backup)?;
                    (backup, counts)
                }
            }
        } else {
            let counts = publish_next(link, &backup)?;
            (backup, counts)
        };
        if !driver::after_publish(link, self.epoch, &counts, || {
            shared.lock().unwrap().active()
        })? {
            return Ok(());
        }
        let opened = counts["at"]["map_ticks"]
            .as_u64()
            .ok_or("region receipt has no map tick")?;
        let why = if self.index == 0 {
            "canyon_exit"
        } else if self.encounter["objective_complete"] == true {
            "earned_exit"
        } else {
            "bypass_exit"
        };
        // A rejected new route leaves the old host encounter untouched.
        // Retire it after the earned exit is physical, before relinquishing
        // ownership of its index or starting the next encounter.
        if self.live() {
            link.call(
                ENCOUNTER,
                json!({"action":"stop","epoch":self.epoch,"index":self.index}),
            )?;
        }
        self.encounter = Value::Null;
        let Prepared {
            place,
            plan,
            decision,
            source,
        } = next;
        self.revision += 1;
        self.index = index;
        {
            let mut state = shared.lock().unwrap();
            state.record(
                json!({"kind":"reveal","tick":tick,"index":index,"source":source,
                "decision":decision,"revision":self.revision,"plan":plan,"why":why,
                "released":self.place.gate,"counts":counts}),
            );
            state.info["previous_geometry"] = self.place.report.take();
            state.info["geometry"] = place.report.clone();
            state.info["committed_by"] = json!(source);
            state.info["committed_decision"] = json!(decision);
            state.info["counts"] = counts;
        }
        self.place = place;
        self.current = Some(plan.clone());
        self.spare = spare;
        self.watch.event(opened, "destination_open");
        if !shared.lock().unwrap().active() {
            return Ok(());
        }
        let result = link.call(
            ENCOUNTER,
            json!({"action":"start","epoch":self.epoch,"index":index,
            "yard":self.place.yard,"deck":self.place.deck,"exit":self.place.exit,
            "arrivals":self.place.arrivals,"to_deck":self.place.to_deck,"squad_size":plan.squad_size,
            "target":plan.target,"objective":plan.objective}),
        );
        self.encounter = match result {
            Ok(status) => status,
            Err(error) => {
                // A rejected start must not leave a sealed, empty location.
                // Only bypass when the host confirms no objective is active.
                let status = link.call(STATUS, json!({"epoch":self.epoch,"index":index}))?;
                if status["phase"] == "inactive" {
                    shared
                        .lock()
                        .unwrap()
                        .record(json!({"kind":"encounter_error","tick":tick,
                        "index":index,"error":error}));
                    self.watch.event(
                        status["at"]["map_ticks"].as_u64().unwrap_or(opened),
                        "encounter_unavailable",
                    );
                    json!({"phase":"bypass","error":error,"objective_complete":false})
                } else {
                    status
                }
            }
        };
        Ok(())
    }
}

pub(super) fn drive(
    link: &mut dyn GameLink,
    shared: &Shared,
    config: &Config,
    tx: SyncSender<()>,
) -> Result<(), String> {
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
    let mut run = Run::new(epoch)?;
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
    run.observe(shared, config, &first, &tx);
    if !config.observe_only && shared.lock().unwrap().active() {
        let counts = publish(
            link,
            epoch,
            &run.place.patches,
            &run.place.instances,
            &[],
            &[],
        )?;
        {
            let mut state = shared.lock().unwrap();
            state.info["geometry"] = run.place.report.clone();
            state.info["counts"] = counts.clone();
            state.record(json!({"kind":"canyon","tick":first.tick,"epoch":epoch}));
            if !state.active() {
                return Ok(());
            }
        }
        if !driver::after_publish(link, epoch, &counts, || shared.lock().unwrap().active())? {
            return Ok(());
        }
        driver::start(link, epoch)?;
    }
    let result = run.play(link, shared, config, &tx, first.tick);
    // Only retire this run's encounter. Keep every committed surface.
    if run.live() {
        let stopped = link.call(
            ENCOUNTER,
            json!({"action":"stop","epoch":epoch,"index":run.index}),
        );
        if let Err(error) = stopped {
            shared
                .lock()
                .unwrap()
                .record(json!({"kind":"stop_error","error":error}));
            result?;
            return Err(error);
        }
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
        let mut checkpoint = [-4.5, 0., 1.];
        while shared.lock().unwrap().active() {
            let Some(mut sample) = driver::next_live(link, self.epoch, tick)? else {
                continue;
            };
            if !shared.lock().unwrap().active() {
                break;
            }
            tick = sample.tick;
            if !config.observe_only {
                if respawn && !sample.dead && sample.pos.is_some() {
                    if !driver::restore(link, self.epoch, checkpoint)? {
                        self.watch.event(tick, "recovered_on_foot");
                    }
                    respawn = false;
                    continue;
                }
                respawn |= sample.dead;
                if self.index > 0 && sample.pos.is_some_and(|p| p[0] >= self.place.entry[0]) {
                    checkpoint = self.place.entry;
                }
                self.update(link, shared, tick)?;
            }
            self.accept(link, shared, tick);
            let at_exit = !sample.dead && sample.pos.is_some_and(|p| self.at_exit(p));
            let earned = !self.live() || self.encounter["objective_complete"] == true;
            if !config.observe_only && at_exit && earned {
                if self.index == MAX_INDEX {
                    self.watch.event(tick, "route_complete");
                    self.observe(shared, config, &sample, tx);
                    break;
                }
                // Preserve any last-second turn or dismount on the old
                // approach, but never push that position with the new
                // encounter. Publication can take several game seconds.
                let previous_zone = self.zone(&sample, false);
                self.watch.sample(&sample, previous_zone);
                self.reveal(link, shared, tick)?;
                if !shared.lock().unwrap().active() {
                    break;
                }
                // The reveal is already committed. A pause resumes the
                // ordinary loop at the new index, without replaying it.
                let Some(fresh) = driver::next_live(link, self.epoch, tick)? else {
                    continue;
                };
                sample = fresh;
                tick = sample.tick;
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
    fn elevated_service_deck_and_terminal_have_real_boundaries() {
        let mut run = Run::new(17).unwrap();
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
