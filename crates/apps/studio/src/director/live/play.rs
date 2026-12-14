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
        self.index > 0 && self.encounter["phase"] != "bypass"
    }

    fn can_redirect(&self) -> bool {
        self.live()
            && self.encounter["objective_complete"] == false
            && self.encounter["alive"].as_u64().is_some_and(|n| n > 0)
    }

    fn zone(&self, sample: &Sample, observe_only: bool) -> &'static str {
        let Some([x, y, _]) = sample.pos else {
            return "unknown";
        };
        if observe_only {
            return "pad";
        }
        if x >= self.place.reveal_x {
            return "exit";
        }
        if x < self.place.entry[0] {
            return "approach";
        }
        let near = |p: [f32; 3]| (p[0] - x).hypot(p[1] - y) <= 14.;
        if near(self.place.deck) {
            if self.index == 0 { "rim" } else { "deck" }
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
        let status = link.call(
            ENCOUNTER,
            json!({"action":"status","epoch":self.epoch,"index":self.index}),
        )?;
        if matches!(status["phase"].as_str(), Some("failed" | "inactive")) {
            // A host that cannot maintain this encounter must not silently
            // grant the objective. Preserve an explicit, unrewarded bypass.
            if status["phase"] == "failed" {
                link.call(
                    ENCOUNTER,
                    json!({"action":"stop","epoch":self.epoch,"index":self.index}),
                )?;
            }
            shared
                .lock()
                .unwrap()
                .record(json!({"kind":"encounter_error","tick":tick,
                "index":self.index,"status":status}));
            self.watch.event(tick, "encounter_unavailable");
            self.encounter =
                json!({"phase":"bypass","error":status["error"],"objective_complete":false});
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
        let why = if self.index == 0 {
            "canyon_exit"
        } else if self.live() {
            "earned_exit"
        } else {
            "bypass_exit"
        };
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
        self.watch.event(tick, "destination_open");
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
                let status = link.call(
                    ENCOUNTER,
                    json!({"action":"status","epoch":self.epoch,"index":index}),
                )?;
                if status["phase"] == "inactive" {
                    shared
                        .lock()
                        .unwrap()
                        .record(json!({"kind":"encounter_error","tick":tick,
                        "index":index,"error":error}));
                    self.watch.event(tick, "encounter_unavailable");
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
        if !link.has(ENCOUNTER) {
            return Err("paired game does not support Incursion encounters".into());
        }
        let host = link.call(
            ENCOUNTER,
            json!({"action":"status","epoch":epoch,"index":1}),
        )?;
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
            state.info["counts"] = counts;
            state.record(json!({"kind":"canyon","tick":first.tick,"epoch":epoch}));
            if !state.active() {
                return Ok(());
            }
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
            let sample = driver::sample(link, self.epoch, Some(tick))?;
            if !shared.lock().unwrap().active() {
                break;
            }
            tick = sample.tick;
            if !config.observe_only {
                if respawn && !sample.dead && sample.pos.is_some() {
                    driver::restore(link, self.epoch, checkpoint)?;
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
            let at_exit = !sample.dead && sample.pos.is_some_and(|p| p[0] >= self.place.reveal_x);
            let earned = !self.live() || self.encounter["objective_complete"] == true;
            if !config.observe_only && at_exit && earned {
                if self.index == MAX_INDEX {
                    self.watch.event(tick, "route_complete");
                    self.observe(shared, config, &sample, tx);
                    break;
                }
                self.reveal(link, shared, tick)?;
            }
            self.observe(shared, config, &sample, tx);
        }
        Ok(())
    }
}
