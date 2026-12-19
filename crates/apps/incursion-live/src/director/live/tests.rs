//! Drive the real worker with game samples. The model's choices are
//! injected at the same gate used by a session, never in the game logic.
use super::*;
use crate::director::obs::GameLink;
use agent_proto::Endpoint;
use base64::{Engine, engine::general_purpose::STANDARD};

/// Patches an island destination adds beyond its 48 mainland patches.
fn island_extra(design: &Value) -> usize {
    serde_json::from_value::<place::Design>(design.clone())
        .map_or(0, |d| place::island_patches(&d) as usize)
}

fn proposal(id: u64, revision: u64) -> Value {
    json!({"run":"trial","epoch":17,"revision":revision,"observation":id,"reason":"driver turned back",
        "action":"plan","design":{"kind":"shore","side":"south","exit":"pass","approach":"split","scale":"wide"},
        "squad_size":3,"target":"yard","objective":"deck"})
}

#[test]
fn geometry_matches_the_full_solved_destination() {
    let design = json!({"kind":"shore","side":"south","scale":"wide"});
    let reply = geometry(4, Some(&design), None).unwrap();
    assert_eq!(reply["neural"]["features"].as_array().unwrap().len(), 7);
    assert!(reply["neural"]["score"].is_null());
    let solved = place::build(4, &serde_json::from_value(design).unwrap()).unwrap();
    assert_eq!(reply["report"], solved.report);
    assert_eq!(reply["instances"], json!(solved.instances));
    let patches: Vec<_> = solved.patches.iter().map(|p| p.wire()).collect();
    assert_eq!(reply["patches"], json!(patches));
}

#[test]
fn only_settled_visits_count_and_continuity_breaks_clear_the_history() {
    use crate::director::expedition::driver::Sample;
    let mut watch = watch::Watch::default();
    let sample = |tick| Sample {
        tick,
        pos: Some([1., 2., 3.]),
        in_vehicle: false,
        dead: false,
    };
    for tick in (0..=120).step_by(6) {
        watch.sample(&sample(tick), "rim", false);
        assert_eq!(watch.visit().is_null(), tick < 120);
    }
    assert_eq!(watch.visit()["dwell_ticks"], 120);
    assert_eq!(watch.visit()["revisits"], 0);
    watch.respond("wait");
    assert!(watch.opportunity().is_none());
    assert_eq!(watch.visit()["response"], "wait");
    for tick in (126..=156).step_by(6) {
        watch.sample(
            &Sample {
                pos: Some([21., 2., 3.]),
                ..sample(tick)
            },
            "road",
            false,
        );
    }
    for tick in (162..=192).step_by(6) {
        watch.sample(&sample(tick), "rim", false);
    }
    assert_eq!(watch.visit()["revisits"], 1);
    assert_eq!(watch.visit()["dwell_ticks"], 30);
    assert!(watch.opportunity().is_some());
    watch.sample(&sample(300), "rim", false);
    assert!(watch.visit().is_null(), "stale sample");
    for tick in (306..=450).step_by(6) {
        watch.sample(&sample(tick), "deck", true);
    }
    assert!(watch.visit().is_null(), "mandatory hold");
    for tick in (456..=576).step_by(6) {
        watch.sample(
            &Sample {
                in_vehicle: true,
                ..sample(tick)
            },
            "yard",
            false,
        );
    }
    assert!(watch.visit().is_null(), "stalled vehicle");
    for tick in (582..=702).step_by(6) {
        watch.sample(&sample(tick), "deck", false);
    }
    assert_eq!(watch.visit()["revisits"], 0);
    watch.sample(
        &Sample {
            dead: true,
            ..sample(708)
        },
        "deck",
        false,
    );
    assert!(watch.visit().is_null());
    for tick in (714..=744).step_by(6) {
        watch.sample(&sample(tick), "deck", false);
    }
    assert!(watch.visit().is_null(), "respawn is not a revisit");
}

#[test]
fn a_parked_ride_does_not_create_a_return_but_driving_away_does() {
    use crate::director::expedition::driver::Sample;
    let mut watch = watch::Watch::default();
    for tick in (0..=288).step_by(6) {
        let away = (216..=246).contains(&tick);
        let sample = Sample {
            tick,
            dead: false,
            in_vehicle: (126..=162).contains(&tick) || (216..=252).contains(&tick),
            pos: Some([if away { 20. } else { 0. }, 0., 4.]),
        };
        watch.sample(&sample, if away { "road" } else { "yard" }, false);
        if tick == 120 {
            watch.respond("wait");
        }
        if tick == 204 {
            assert!(watch.visit().is_null());
            assert!(watch.answered());
        }
    }
    assert_eq!(watch.visit()["revisits"], 1);
    assert!(watch.opportunity().is_some());
}

#[test]
fn leaving_an_answered_visit_does_not_reopen_its_stamp_for_planning() {
    let mut gate = Gate::default();
    gate.observe(1, 0, 120, None, false, false);
    gate.observe(2, 0, 126, None, true, false);
    let mut now = json!({"run":"trial","epoch":17,"tick":126,"can_plan":true});
    assert!(gate.submit("rush", &proposal(1, 0), &now).is_err());
    now["can_plan"] = json!(false);
    assert!(gate.submit("rush", &proposal(2, 0), &now).is_err());
    now["can_plan"] = json!(true);
    assert!(gate.submit("rush", &proposal(2, 0), &now).is_ok());
}

#[test]
fn redirect_must_name_an_open_local_visit_on_both_samples() {
    let mut gate = Gate::default();
    let mut now = json!({"run":"trial","epoch":17,"tick":156,"can_redirect":true,
        "visit":{"id":9,"zone":"deck"},"encounter":{"target":"yard","pending_target":null}});
    let mut act = json!({"action":"redirect","run":"trial","epoch":17,"revision":0,
        "observation":1,"target":"deck","reason":"Patrol can see the deck visit."});
    gate.observe(1, 0, 120, None, true, false);
    gate.observe(2, 0, 150, Some(9), true, true);
    assert!(gate.submit("rush", &act, &now).is_err());
    act["observation"] = json!(2);
    now["visit"]["id"] = json!(10);
    assert!(gate.submit("rush", &act, &now).is_err());
    now["visit"]["id"] = json!(9);
    now["encounter"]["pending_target"] = json!("deck");
    assert!(gate.submit("rush", &act, &now).is_err());
    now["encounter"]["pending_target"] = Value::Null;
    act["target"] = json!("yard");
    assert!(gate.submit("rush", &act, &now).is_err());
    act["target"] = json!("deck");
    assert!(gate.submit("rush", &act, &now).is_ok());
}

#[test]
fn only_real_unanswered_observations_from_this_revision_are_valid() {
    let mut gate = Gate::default();
    let mut now = json!({"run":"trial","epoch":17,"tick":600,"can_plan":true});
    gate.observe(1, 0, 1, None, true, false);
    gate.observe(2, 0, 600, None, true, false);
    for (field, bad) in [
        ("epoch", json!(8)),
        ("run", json!("other")),
        ("revision", json!(2)),
        ("observation", json!(3)),
        ("squad_size", json!(0)),
        ("squad_size", json!(5)),
        ("reason", json!(" ")),
        ("method", json!("sim.spawn")),
        ("design", json!({"x":1})),
        ("design", json!([])),
        ("target", json!("player")),
        ("sequence", json!("random")),
        ("sequence", json!(null)),
    ] {
        let mut input = proposal(1, 0);
        input[field] = bad;
        assert!(gate.submit("rush", &input, &now).is_err(), "{input}");
    }
    assert_eq!(gate.submit("rush", &proposal(1, 0), &now), Ok(1));
    assert!(gate.submit("rush", &proposal(2, 0), &now).is_err());
    let d = gate.queued.take().unwrap();
    assert!(
        matches!(&d.request.action, gate::Action::Plan(p) if p.sequence == gate::Sequence::Single)
    );
    assert_eq!(d.obs_tick, 1);
    assert!(d.fresh(1, 600).is_err());
    assert!(d.fresh(0, 2702).is_err());
    assert!(gate.submit("rush", &proposal(1, 0), &now).is_err());
    gate.observe(3, 1, 602, None, true, false);
    assert!(gate.submit("rush", &proposal(2, 1), &now).is_err());
    now["tick"] = json!(4000);
    assert!(gate.submit("rush", &proposal(3, 1), &now).is_err());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    StopAtProbe,
    StopDuringFrameWait(usize),
    PauseAtReveal,
    Occupied,
    RejectFirst,
    // Refuse this many destination uploads after the opening.
    RejectPublishes(u8),
    RejectSecondStart,
    DefeatedThenRefused,
    EndFirst(&'static str),
    Native,
    MissingWebCommit,
    NativeStopRejected,
    NativeStopReplyLost,
    NativeFinalStopFailed,
    NativeFailedRetired { index: u64, lost: bool },
    NativeEmptyActors,
    NativeReplacement,
    NativeDeath,
    NativeCountMismatch,
    NativeDuplicateDefender,
    NativeExtraWrongFloor,
    NativeJourney { missing_defender: bool },
    NativeWrongFloor,
    NativeStaleWalk,
    NativeControlAsPost,
    NativeStartReplyLost { replaced: bool },
    NativeStaleCut,
}

impl Fault {
    fn native(self) -> bool {
        matches!(
            self,
            Self::Native
                | Self::MissingWebCommit
                | Self::NativeStopRejected
                | Self::NativeStopReplyLost
                | Self::NativeFinalStopFailed
                | Self::NativeFailedRetired { .. }
                | Self::NativeEmptyActors
                | Self::NativeReplacement
                | Self::NativeDeath
                | Self::NativeCountMismatch
                | Self::NativeDuplicateDefender
                | Self::NativeExtraWrongFloor
                | Self::NativeJourney { .. }
                | Self::NativeWrongFloor
                | Self::NativeStaleWalk
                | Self::NativeControlAsPost
                | Self::NativeStartReplyLost { .. }
                | Self::NativeStaleCut
        )
    }
}

struct Game {
    shared: Shared,
    // Input script time excludes the simulated publication stalls.
    tick: u64,
    elapsed_during_reveals: u64,
    handover: bool,
    fresh_position: bool,
    bytes: usize,
    staged: Vec<u8>,
    webs: usize,
    commits: usize,
    starts: Vec<Value>,
    redirects: usize,
    observe_only: bool,
    fault: Fault,
    paused_once: bool,
    stops: Vec<u64>,
}

impl Game {
    fn retirement(&self, index: u64, commit: &Value) -> Value {
        let failed =
            matches!(self.fault, Fault::NativeFailedRetired { index: at, .. } if at == index);
        let phase = if failed { "failed" } else { "stopped" };
        let error = failed.then_some("lost native actor during publication");
        json!({"epoch":17,"index":index,"phase":phase,"error":error,
            "native":{"commit":commit,"retired":true,"phase":phase,"error":error}})
    }

    fn on_sample(&mut self) {
        let mut state = self.shared.lock().unwrap();
        let obs = state.observation.clone();
        if state.info["source"] == "neural" {
            assert!(!state.session_open && state.push.is_none());
            assert_eq!(obs["traversal"], state.info["native"] != true);
            assert_eq!(obs["can_redirect"], false);
            if matches!(self.fault, Fault::NativeJourney { .. }) {
                if self.tick == 84 {
                    assert_eq!(obs["index"], 4);
                    assert!(obs["player"]["position"][0].as_f64().unwrap() < 500.);
                    self.elapsed_during_reveals += 480;
                }
                if self.tick == 96 {
                    assert_eq!(obs["index"], 4);
                    state.phase = "stopping";
                }
                assert!(self.tick <= 96);
                return;
            }
            if self.tick == 42 {
                assert_eq!(obs["index"], 2);
                state.phase = "stopping";
            }
            assert!(self.tick <= 42);
            return;
        }
        let n = obs["observation"].as_u64().unwrap();
        let r = obs["revision"].as_u64().unwrap();
        match self.tick {
            6 => {
                assert_eq!(obs["index"], 0);
                let mut choice = proposal(n, r);
                choice["design"]["kind"] = json!("freight");
                state.act("scripted", choice).unwrap();
            }
            18 => {
                assert_eq!(obs["pending"]["design"]["kind"], "freight");
                assert_eq!(obs["player"]["in_vehicle"], false);
                let mut plan = proposal(n, r);
                plan["sequence"] = json!(if obs["traversal"] == true {
                    "relay"
                } else {
                    "either"
                });
                state.act("scripted", plan).unwrap();
            }
            24 => {
                assert_eq!(obs["pending"]["design"]["kind"], "shore");
                assert_eq!(obs["recent"][1]["result"]["supersedes"], 1);
                if self.observe_only {
                    state.phase = "stopping";
                }
            }
            30 => {
                assert_eq!(obs["index"], 1);
                assert_eq!(obs["tick"], 106);
                assert_eq!(obs["encounter"]["at"]["map_ticks"], 103);
                assert_eq!(obs["player"]["position"][0].as_f64(), Some(209.0));
                let events = obs["events"].as_array().unwrap();
                assert!(
                    events
                        .iter()
                        .any(|v| v["event"] == "exit" && v["tick"] == 24)
                );
                assert!(
                    events
                        .iter()
                        .any(|v| v["event"] == "destination_open" && v["tick"] == 95)
                );
                assert!(state.act("scripted", proposal(n - 1, r - 1)).is_err());
                assert_eq!(obs["can_redirect"], false, "only on the approach");
                assert!(
                    state
                        .act(
                            "scripted",
                            json!({"action":"redirect","target":"deck","reason":"climbing",
                    "run":"trial","epoch":17,"revision":r,"observation":n}),
                        )
                        .is_err()
                );
            }
            36 => {
                // Already at the trigger, but the host has not awarded the exit.
                assert_eq!(obs["index"], 1);
                if self.fault == Fault::DefeatedThenRefused {
                    assert_eq!(obs["encounter"]["phase"], "cleared");
                    assert_eq!(obs["can_redirect"], false);
                    assert_eq!(obs["gate"]["ready"], false);
                } else {
                    assert_eq!(obs["encounter"]["target"], "yard");
                }
                if obs["traversal"] == true {
                    assert_eq!(obs["mode"], "traversal");
                    assert_eq!(obs["encounter"]["phase"], "traversal");
                    assert_eq!(obs["encounter"]["secured"], json!(["deck"]));
                    assert_eq!(obs["encounter"]["objective"], "yard");
                    assert_eq!(obs["current"]["objective"], "deck");
                    assert_eq!(obs["gate"]["ready"], false);
                    assert_eq!(obs["can_redirect"], false);
                }
                assert_eq!(obs["encounter"]["objective_complete"], false);
            }
            42 => {
                assert_eq!(obs["index"], 2);
                assert_eq!(state.info["committed_by"], "fallback");
                if self.fault == Fault::DefeatedThenRefused {
                    assert_eq!(obs["encounter"]["phase"], "bypass");
                    assert_eq!(obs["encounter"]["objective_complete"], false);
                    assert_eq!(obs["gate"]["ready"], true);
                    return;
                }
                state.phase = "stopping";
            }
            48 if self.fault == Fault::DefeatedThenRefused => {
                assert_eq!(obs["index"], 3);
                assert_eq!(obs["encounter"]["phase"], "active");
                state.phase = "stopping";
            }
            12 => {}
            _ => panic!("unexpected tick {}", self.tick),
        }
    }
}

impl GameLink for Game {
    fn has(&self, _: &str) -> bool {
        true
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        // Mirror the lab sequence. The player reaches the gate at +0,
        // terrain commits at +71, the host starts its encounter at +79
        // and the next player read sees nine more units travelled at +82.
        let now = self.tick + self.elapsed_during_reveals;
        let settled = now + if self.handover { 74 } else { 3 };
        Ok(match method {
            "sim.pools" => json!({"at":{"map_ticks":now}}),
            "render.stats" => json!({"effects":{"particles":{"drawn":42}}}),
            "edit.map" => {
                if self.fault == Fault::PauseAtReveal && self.paused_once {
                    let mut state = self.shared.lock().unwrap();
                    assert!(state.observation.is_null() && state.push.is_none());
                    assert!(state.gate.queued.is_none());
                    assert_eq!(state.status()["index"], 1);
                    assert!(state.act("owner", proposal(4, 2)).is_err());
                    state.phase = "stopping";
                }
                json!({"epoch":17,"name":"incursion","at":{"phase":"gameplay","map_ticks":settled},
                "session":{"kind":"mp_host","writes":true},"incursion_local":true})
            }
            "session.when" => {
                if params["until"]["phase"] == "gameplay" {
                    assert_eq!(params["until"]["map_ticks"], settled);
                    if let Fault::StopDuringFrameWait(index) = self.fault
                        && self.commits == index + 1
                    {
                        let mut handle = Handle::default();
                        handle.state = Some(self.shared.clone());
                        let status = handle.stop();
                        assert_eq!(status["index"], index);
                        assert_eq!(status["history"].as_array().unwrap().len(), index);
                        assert_eq!(status["history"][index - 1], status["current"]["design"]);
                        assert_eq!(status["geometry"]["design"], status["current"]["design"]);
                        assert_eq!(status["counts"]["at"]["map_ticks"], settled - 3);
                        let islands: usize = status["history"].as_array().unwrap().iter().map(island_extra).sum();
                        assert_eq!(status["journey_counts"]["patches"], (index + 1) * 48 + islands);
                        assert!(handle.observe(false).is_null());
                        return Err("session.when: timed out before the condition held".into());
                    }
                    return Ok(json!({}));
                }
                self.fresh_position = false;
                if std::mem::take(&mut self.handover) {
                    if self.fault == Fault::PauseAtReveal {
                        self.paused_once = true;
                        return Err("session.when: timed out before the condition held".into());
                    }
                    self.elapsed_during_reveals += 82;
                    self.fresh_position = true;
                    return Ok(json!({}));
                }
                if self.tick == 30 && !self.paused_once {
                    self.paused_once = true;
                    return Err("session.when: timed out before the condition held".into());
                }
                self.tick =
                    params["until"]["map_ticks"].as_u64().unwrap() - self.elapsed_during_reveals;
                self.on_sample();
                json!({})
            }
            "world.object" => json!({"object":{"kind":"player","id":"player.0","unit":"0001"}}),
            "sim.objects" => {
                if matches!(self.tick, 6 | 12 | 18)
                    && self.shared.lock().unwrap().info["source"] == "neural"
                {
                    let x = 76 + self.tick * 2 / 3;
                    return Ok(json!({"at":{"map_ticks":now},"objects":[
                        {"id":"0x0001","kind":"bipd","position":[0,0,0],"parent":"0x0002"},
                        {"id":"0x0002","kind":"vehi","position":[x,24,9]}]}));
                }
                let x = match self.tick {
                    0 => -3,
                    6 => 26,
                    12 => 60,
                    18 => 90,
                    24 => 200,
                    78.. if matches!(self.fault, Fault::NativeJourney { .. }) => 380,
                    72.. if matches!(self.fault, Fault::NativeJourney { .. }) => 1204,
                    60.. if matches!(self.fault, Fault::NativeJourney { .. }) => 968,
                    48.. if matches!(self.fault, Fault::NativeJourney { .. }) => 712,
                    42 if matches!(self.fault, Fault::NativeJourney { .. }) => 606,
                    30 if matches!(self.fault, Fault::NativeJourney { .. }) => 390,
                    30 if self.fault.native() => 354,
                    42.. if self.fault == Fault::DefeatedThenRefused => 712,
                    _ => 456,
                };
                let x = match (self.fresh_position, self.fault.native()) {
                    (true, true) if x == 390 => 388,
                    (true, true) => x + 150,
                    (true, false) => x + 9,
                    _ => x,
                };
                let riding = match self.fault {
                    Fault::NativeJourney { .. } => matches!(self.tick, 36 | 60),
                    Fault::NativeDuplicateDefender | Fault::NativeExtraWrongFloor => self.tick == 24,
                    _ => self.tick == 6,
                };
                let parent = riding.then_some("0x0002");
                // The native journey crosses on the bed, but starts, as the
                // game does, with the player standing on the pad.
                let z = if matches!(self.fault, Fault::NativeJourney { .. }) && self.tick > 0 {
                    4
                } else {
                    1
                };
                json!({"at":{"map_ticks":now},"objects":[
                    {"id":"0x0001","kind":"bipd","position":[x,0,z],"parent":parent},
                    {"id":"0x0002","kind":"vehi","position":[x+5,0,1],"definition":"0x0003",
                     "vitality":{"depleted":false},"up":[0,0,1]}]})
            }
            _ if self.observe_only => {
                panic!("unexpected game method in observe-only run: {method}")
            }
            "edit.tags" => {
                json!({"tags":[{"name":r"objects\vehicles\warthog\warthog","tag":"0x0003"}]})
            }
            "world.patches" => {
                if self.fault == Fault::StopAtProbe && self.commits == 1 {
                    self.shared.lock().unwrap().phase = "stopping";
                }
                json!({"patches":[]})
            }
            "world.instances" => json!({"instances":[]}),
            "edit.stage.put" => {
                let chunk = STANDARD.decode(params["bytes"].as_str().unwrap()).unwrap();
                self.bytes += chunk.len();
                if self.fault.native() {
                    self.staged.extend_from_slice(&chunk);
                }
                json!({"stage":1,"len":self.bytes})
            }
            "world.region.set" => {
                if let Some(ids) = params["remove_instances"].as_array() {
                    assert_eq!(
                        ids,
                        &[json!(format!(
                            "live.{}.web.{}:0",
                            self.commits - 2,
                            self.webs % 3
                        ))]
                    );
                    self.webs += 1;
                    let mut receipt = json!({"at":{"map_ticks":now+71},"removed_instances":1,
                        "commit":self.commits*10+self.webs%3+if self.webs%3==0{3}else{0}});
                    if self.fault == Fault::MissingWebCommit && self.webs == 3 {
                        receipt["commit"] = Value::Null;
                    }
                    if self.fault == Fault::NativeStaleCut && self.webs == 3 {
                        receipt["commit"] = json!(22);
                    }
                    return Ok(receipt);
                }
                self.bytes = 0;
                if self.fault == Fault::StopAtProbe && self.commits == 1 {
                    return Err("proposal refused before Stop".into());
                }
                if self.fault == Fault::RejectFirst && self.commits == 1 {
                    self.fault = Fault::None;
                    return Err("proposal refused".into());
                }
                if let Fault::RejectPublishes(n @ 1..) = self.fault
                    && self.commits == 1
                {
                    self.fault = Fault::RejectPublishes(n - 1);
                    return Err("region refused".into());
                }
                self.commits += 1;
                self.handover = self.commits > 1;
                let mut receipt = json!({"live_patches":self.commits,"commit":self.commits*10,
                    "at":{"map_ticks":now+if self.handover {71} else {0}}});
                if !self.staged.is_empty() {
                    let staged: Value =
                        serde_json::from_slice(&std::mem::take(&mut self.staged)).unwrap();
                    if self.handover {
                        let index = self.commits - 1;
                        assert_eq!(staged["walk"]["index"], index);
                        let y = staged["walk"]["y"].as_i64().unwrap();
                        let q = pathfind::incursion::quads(index as u8, y as i32).unwrap();
                        let [crew, defender] = pathfind::incursion::posts(&q);
                        let x = q[0][0][0];
                        // Synthetic host receipt for the staged walk. The
                        // original generation survives the portal edits.
                        receipt["walk"] = json!({"index":index,"generation":self.commits*10,"y":y,
                            "surfaces":[10,11,12,13,14],"sectors":[20,21,22,23,24],
                            "crew":crew,"defender":defender,
                            "start":[x+1.,y,q[0][0][2]],"deck":[x+54.,y,q[3][0][2]],"below":[x+54.,y,q[4][0][2]]});
                        if self.fault == Fault::NativeControlAsPost && index == 2 {
                            receipt["walk"]["defender"] = receipt["walk"]["deck"].clone();
                        }
                        if self.fault == Fault::NativeStaleWalk && index == 2 {
                            receipt["walk"]["generation"] = json!(20);
                        }
                    } else {
                        assert!(staged.get("walk").is_none());
                    }
                }
                receipt
            }
            "incursion.status" | "incursion.encounter" => {
                assert_eq!(params["epoch"], 17);
                let index = params["index"].as_u64().unwrap();
                match params["action"].as_str().unwrap_or("status") {
                    "status"
                        if self
                            .starts
                            .last()
                            .is_none_or(|start| start["index"] != index) =>
                    {
                        return Ok(json!({"phase":"inactive","ready":true,"native_ready":true,
                            "traversal_ready":self.fault != Fault::Occupied}));
                    }
                    "status" if index == 1 && self.fault == Fault::DefeatedThenRefused => {
                        return Ok(json!({"phase":"cleared","alive":0,"target":"yard",
                            "objective":"deck","objective_complete":self.tick>=36}));
                    }
                    "status" if self.tick == 36 => {
                        if let Fault::EndFirst(phase) = self.fault {
                            return Ok(json!({"phase":phase,"objective_complete":false,"alive":0}));
                        }
                    }
                    "start"
                        if index == 2
                            && matches!(
                                self.fault,
                                Fault::RejectSecondStart | Fault::DefeatedThenRefused
                            ) =>
                    {
                        assert_eq!(self.stops, [1]);
                        return Err("no arrival path".into());
                    }
                    "start" => {
                        if self.fault.native() {
                            assert_eq!(self.stops.len(), self.starts.len());
                            assert_eq!(self.webs, 3 * index.min(4) as usize);
                            assert_eq!(params["traversal"], true);
                            assert!((1..=13).contains(&params["squad_size"].as_u64().unwrap()));
                            assert_eq!(params["arrivals"], json!([]));
                        }
                        self.starts.push(params.clone());
                        if index == 1 && matches!(self.fault, Fault::NativeStartReplyLost { .. }) {
                            return Err("lost Start acknowledgement".into());
                        }
                    }
                    "redirect" => self.redirects += 1,
                    "stop" => {
                        if self.fault.native() {
                            let start = self.starts.last().unwrap();
                            assert_eq!(params["index"], start["index"]);
                            assert_eq!(params["commit"], start["native"]["commit"]);
                            self.stops.push(index);
                            if self.fault == Fault::NativeFinalStopFailed && index == 2 {
                                return Err("native erase failed".into());
                            }
                            if self.fault == (Fault::NativeFailedRetired { index, lost: true }) {
                                return Err("stop receipt lost".into());
                            }
                            if self.stops.len() == 1 {
                                match self.fault {
                                    Fault::NativeStopRejected => {
                                        return Err("stop never reached host".into());
                                    }
                                    Fault::NativeStopReplyLost => {
                                        return Err("stop receipt lost".into());
                                    }
                                    _ => {}
                                }
                            }
                            return Ok(self.retirement(index, &params["commit"]));
                        }
                        self.stops.push(index)
                    }
                    "status" => {}
                    _ => panic!(),
                }
                let plan = self.starts.last().unwrap();
                if self.fault.native() {
                    if self.stops.last() == Some(&index)
                        && (self.fault == Fault::NativeStopReplyLost
                            || self.fault == (Fault::NativeFailedRetired { index, lost: true }))
                    {
                        return Ok(self.retirement(index, &plan["native"]["commit"]));
                    }
                    let site = plan["native"]["site"].as_u64().unwrap_or(index);
                    let slot = 14 * ((site - 1) % 2);
                    let salt = index << 16;
                    let defenders = plan["squad_size"].as_u64().unwrap();
                    let mut actors = json!([
                        {"role":"crew","slot":slot,"squad":slot+7,"team":0,"opposed_to_player":false,
                         "class_row":1,"character":2,"actor":salt+1,"unit":salt+0x10002,
                         "position":plan["native"]["start"],"alive":true}
                    ]);
                    let landing: [f32; 3] =
                        serde_json::from_value(plan["native"]["deck"].clone()).unwrap();
                    let layout = serde_json::from_value(plan["native"]["formation"].clone()).unwrap();
                    let posts = pathfind::incursion::formation(landing, layout).unwrap();
                    for j in 0..defenders {
                        let class_row = if matches!(j, 0 | 4 | 7) { 2 } else { 3 };
                        actors.as_array_mut().unwrap().push(json!({
                            "role":"defender","slot":slot+1+j,"squad":slot+8+j,"team":2,
                            "opposed_to_player":true,"class_row":class_row,"character":class_row+1,
                            "actor":salt+2+j,"unit":salt+0x10003+j,
                            "position":posts[j as usize],"alive":true
                        }));
                    }
                    if self.fault == Fault::NativeDuplicateDefender {
                        actors[2]["unit"] = actors[1]["unit"].clone();
                    }
                    let mut placement = actors.clone();
                    let mut alive = 1 + defenders;
                    if self.fault
                        == (Fault::NativeJourney {
                            missing_defender: true,
                        })
                        && index == 4
                    {
                        actors.as_array_mut().unwrap().pop();
                        alive -= 1;
                    } else if self.fault == Fault::NativeExtraWrongFloor {
                        // A stores guard at dispatch XY must settle downstairs.
                        placement[7]["position"][2] = json!(7.5);
                    } else if self.fault == Fault::NativeWrongFloor {
                        placement[1]["position"][2] = json!(4.03);
                    } else if self.fault == Fault::NativeEmptyActors {
                        actors = json!([{}, {}]);
                    } else if params["action"] != "start" {
                        match self.fault {
                            Fault::NativeStartReplyLost { replaced } if index == 1 => {
                                actors[0]["position"][0] = json!(321.);
                                actors[1]["alive"] = json!(false);
                                alive -= 1;
                                if replaced {
                                    actors[1]["unit"] = json!(0x30003);
                                }
                            }
                            Fault::NativeReplacement => actors[1]["unit"] = json!(0x30003),
                            Fault::NativeDeath => {
                                actors[1]["alive"] = json!(false);
                                alive -= 1;
                            }
                            Fault::NativeJourney { .. } if index == 2 && self.tick >= 48 => {
                                for actor in &mut actors.as_array_mut().unwrap()[1..] {
                                    actor["alive"] = json!(false);
                                }
                                alive = 1;
                            }
                            Fault::NativeCountMismatch => alive = 1,
                            _ => {}
                        }
                    }
                    let complete = if matches!(self.fault, Fault::NativeJourney { .. }) {
                        self.tick >= 24 + 12 * index
                    } else {
                        self.tick >= 36 && index == 1
                    };
                    return Ok(
                        json!({"mode":"native","epoch":17,"index":index,"phase":"active","traversal":false,
                        "native":{"site":site, "commit":plan["native"]["commit"],"generation":plan["native"]["generation"],
                            "phase":"active","mobile":false,"area_orders":true,"retired":false,"placement":placement,"actors":actors,"alive":alive},
                        "objective":plan["objective"],"sequence":plan["sequence"],"secured":[],
                        "objective_complete":complete,"alive":alive,"at":{"map_ticks":now}}),
                    );
                }
                let traversal = plan["traversal"] == true;
                let relay = plan["sequence"] == "relay" && self.tick >= 30;
                let complete = self.tick >= 36 && self.starts.len() == 1;
                json!({"phase":if traversal {"traversal"} else {"active"},"traversal":traversal,"target":plan["target"],
                    "objective":if relay {"yard"} else {"deck"},"sequence":plan["sequence"],
                    "secured":match (relay,complete) {
                        (true,true) => vec!["deck","yard"], (true,false) | (false,true) => vec!["deck"],
                        _ => vec![],
                    },"pending_target":null,
                    "at":{"map_ticks":now+if params["action"]=="start" {79} else {0}},
                    "objective_complete":complete,"alive":if traversal {0} else {2}})
            }
            "incursion.run" => json!({"epoch":params["epoch"],"seed":params["seed"]}),
            "incursion.extraction" => json!({"accepted":true,"at":params["at"],"extracted":false}),
            "incursion.extraction.status" => json!({"accepted":true,"extracted":false}),
            _ => panic!("unexpected game call {method}"),
        })
    }
}

#[test]
fn malformed_or_substituted_native_rosters_retire_the_original_encounter() {
    for fault in [
        Fault::NativeEmptyActors,
        Fault::NativeReplacement,
        Fault::NativeCountMismatch,
        Fault::NativeDuplicateDefender,
    ] {
        let (game, _, result) = trial_source(false, fault, true, Some(42));
        assert!(result.unwrap_err().contains("native roster"));
        assert_eq!(game.starts.len(), 1);
        assert_eq!(game.stops, [1]);
    }
}

#[test]
fn delayed_start_recovery_keeps_verified_movement_and_loss_but_refuses_substitution() {
    for replaced in [false, true] {
        let (game, rows, result) = trial_source(
            false,
            Fault::NativeStartReplyLost { replaced },
            true,
            Some(42),
        );
        if replaced {
            assert!(result.unwrap_err().contains("native roster"));
            assert_eq!(game.stops, [1]);
            continue;
        }
        result.unwrap();
        assert_eq!(game.stops, [1, 2]);
        assert_eq!(game.starts.len(), 2);
        assert!(rows.iter().any(|row| {
            let n = &row["obs"]["encounter"]["native"];
            n["placement"][0]["position"] == game.starts[0]["native"]["start"]
                && n["actors"][0]["position"][0].as_f64() == Some(321.)
                && n["placement"][1]["alive"] == true
                && n["actors"][1]["alive"] == false
        }));
    }
}

#[test]
fn verified_native_losses_keep_the_same_roster_through_handover() {
    let (game, rows, result) = trial_source(false, Fault::NativeDeath, true, Some(42));
    result.unwrap();
    assert_eq!(game.stops, [1, 2]);
    assert!(matches!(game.starts[1]["squad_size"].as_u64(), Some(10 | 12)));
    assert!(rows.iter().any(|row| {
        let encounter = &row["obs"]["encounter"];
        encounter["index"] == 1
            && encounter["alive"] == game.starts[0]["squad_size"]
            && encounter["native"]["actors"][1]["alive"] == false
    }));
}

#[test]
fn confirmed_retirement_preserves_late_failure_without_repeating_stop() {
    for index in [1, 2] {
        for lost in [false, true] {
            let fault = Fault::NativeFailedRetired { index, lost };
            let (game, rows, result) = trial_source(false, fault, true, Some(42));
            assert_eq!(game.commits, 3);
            assert_eq!(game.starts.len(), index as usize);
            assert_eq!(game.stops, (1..=index).collect::<Vec<_>>());
            assert!(!rows.iter().any(|r| r["kind"] == "stop_error"));
            assert!(rows.iter().any(|r| r["kind"] == "encounter_error"
                && r["index"] == index
                && r["status"]["native"]["retired"] == true));
            let mut state = game.shared.lock().unwrap();
            state.finish(result);
            let status = state.status();
            assert_eq!(status["state"], "failed");
            let error = status["error"].as_str().unwrap();
            assert!(error.contains("lost native actor during publication"));
            assert!(error.contains(&format!("index {index}, commit {}", 13 + 10 * index)));
        }
    }
}

#[test]
fn explicit_stop_reports_failure_until_native_retirement_is_confirmed() {
    let (game, rows, result) = trial_source(false, Fault::NativeFinalStopFailed, true, Some(42));
    assert_eq!(game.stops, [1, 2]);
    assert!(rows.iter().any(|r| r["kind"] == "stop_error"));
    let mut state = game.shared.lock().unwrap();
    assert_eq!(state.phase, "stopping");
    state.finish(result);
    let status = state.status();
    assert_eq!(status["state"], "failed");
    let error = status["error"].as_str().unwrap();
    assert!(error.contains("index 2, commit 33") && error.contains("native erase failed"));
}

#[test]
fn failed_native_handover_retries_only_the_old_squad_during_cleanup() {
    let (game, _, result) = trial_source(false, Fault::NativeStopRejected, true, Some(42));
    assert!(result.unwrap_err().contains("index 1, commit 23"));
    assert_eq!(game.commits, 3);
    assert_eq!(game.webs, 6);
    assert_eq!(game.starts.len(), 1);
    assert_eq!(game.stops, [1, 1]);
}

#[test]
fn lost_native_stop_reply_is_reconciled_without_a_second_erase() {
    let (game, _, result) = trial_source(false, Fault::NativeStopReplyLost, true, Some(42));
    let mut state = game.shared.lock().unwrap();
    state.finish(result);
    assert_eq!(state.status()["state"], "stopped");
    assert_eq!(game.starts.len(), 2);
    assert_eq!(game.stops, [1, 2]);
}

#[test]
fn native_crossings_size_defenders_and_require_every_identity_before_completion() {
    for missing_defender in [false, true] {
        let fault = Fault::NativeJourney { missing_defender };
        let (game, rows, result) = trial_source(false, fault, true, Some(42));
        assert_eq!((game.commits, game.webs, game.redirects), (5, 12, 0), "{result:?}");
        // Destination 4's completed objective offers the extraction.
        // Driving back to site 1 afterwards is no revisit.
        assert_eq!(game.starts.len(), 4, "{result:?}");
        assert_eq!(game.stops, (1..=4).collect::<Vec<_>>());
        assert!(rows.iter().all(|r| r["kind"] != "revisit"));
        if !missing_defender {
            let offer = rows.iter().find(|r| r["kind"] == "extraction").unwrap();
            assert_eq!((offer["index"].as_u64(), offer["why"].as_str()), (Some(4), Some("objective_complete")));
            assert_eq!(offer["reply"]["accepted"], true);
            assert!(rows.iter().all(|r| r["kind"] != "summary"));
        }
        for (i, start) in game.starts.iter().take(4).enumerate() {
            let index = i + 1;
            let reveal = rows
                .iter()
                .find(|r| r["kind"] == "reveal" && r["index"] == index)
                .unwrap();
            let walk = &reveal["counts"]["walk"];
            let native = &start["native"];
            // On foot, driving, on foot after clearing dispatch with the
            // ally alive, then driving past surviving defenders.
            let defenders = 10usize + usize::from(reveal["pacing"] == "pressure")
                + 2 * usize::from(reveal["plan"]["design"]["scale"] == "wide");
            assert_eq!(start["squad_size"], defenders);
            assert_eq!(reveal["plan"]["squad_size"], defenders);
            assert_eq!(start["index"], index);
            assert_eq!(native["generation"], reveal["counts"]["commit"]);
            assert_eq!(native["commit"], 23 + 10 * i);
            let path = start["to_deck"].as_array().unwrap();
            assert_eq!(path.first(), Some(&start["yard"]));
            assert_eq!(path.last(), Some(&start["deck"]));
            let point = |v: &Value| serde_json::from_value::<[f32; 3]>(v.clone()).unwrap();
            assert_eq!(point(&native["start"]), point(&walk["start"]));
            assert_ne!(point(&native["start"]), point(&walk["crew"]));
            assert_eq!(point(&native["deck"]), point(&walk["defender"]));
            assert_ne!(point(&native["deck"]), point(&walk["deck"]));
            assert_eq!(native["formation"], reveal["formation"]);
            let layout = serde_json::from_value(reveal["formation"].clone()).unwrap();
            let posts = pathfind::incursion::formation(point(&walk["defender"]), layout).unwrap();
            let sample = rows
                .iter()
                .find(|r| r["kind"] == "obs" && r["obs"]["index"] == index);
            if missing_defender && index == 4 {
                assert!(sample.is_none());
                continue;
            }
            let encounter = &sample.unwrap()["obs"]["encounter"];
            assert_eq!(encounter["alive"], 1 + defenders);
            let actors = &encounter["native"]["actors"];
            assert_eq!(actors.as_array().unwrap().len(), 1 + defenders);
            for j in 0..=defenders {
                assert_eq!(actors[j]["role"], if j == 0 { "crew" } else { "defender" });
                assert_eq!(actors[j]["slot"], (i % 2) * 14 + j);
                assert_eq!(actors[j]["class_row"], [1, 2, 3, 3, 3, 2, 3, 3, 2, 3, 3, 3, 3, 3][j]);
                assert_eq!(actors[j]["opposed_to_player"], j != 0);
                assert_eq!(actors[j]["team"], if j == 0 { 0 } else { 2 });
                assert_eq!(actors[j]["alive"], true);
                if j > 0 {
                    assert_eq!(point(&actors[j]["position"]), posts[j - 1]);
                }
            }
            assert_ne!(actors[0]["actor"], actors[1]["actor"]);
            assert_ne!(actors[0]["unit"], actors[1]["unit"]);
        }
        let mut state = game.shared.lock().unwrap();
        state.finish(result);
        let status = state.status();
        if missing_defender {
            assert_eq!(status["state"], "failed");
            assert!(status["error"].as_str().unwrap().contains("native roster"));
        } else {
            assert_eq!(status["state"], "stopped");
            let streamed = rows
                .iter()
                .position(|r| r["kind"] == "stream" && r["active"] == 1)
                .unwrap();
            let entered = rows
                .iter()
                .position(|r| r["kind"] == "reveal" && r["index"] == 2)
                .unwrap();
            assert!(
                rows[streamed..entered]
                    .iter()
                    .any(|r| r["obs"]["streamed"] == 2
                        && r["obs"]["index"] == 1
                        && r["obs"]["encounter"]["objective_complete"] == false)
            );
        }
    }
}

#[test]
fn invalid_native_ground_or_nonce_never_authorizes_another_start() {
    for (fault, reason, webs, starts) in [
        (Fault::NativeStaleWalk, "wrong native walk binding", 3, 1),
        (
            Fault::NativeControlAsPost,
            "native defender does not match solved ground",
            3,
            1,
        ),
        (Fault::NativeStaleCut, "stale native region commit", 3, 0),
        (Fault::NativeWrongFloor, "unverified native landing", 3, 1),
        (Fault::NativeExtraWrongFloor, "unverified native landing", 3, 1),
    ] {
        let (game, _, result) = trial_source(false, fault, true, Some(42));
        assert!(result.unwrap_err().contains(reason));
        assert_eq!(game.webs, webs);
        assert_eq!(game.starts.len(), starts);
        assert_eq!(game.stops.len(), starts);
    }
}

#[test]
fn native_handover_uses_last_web_commit_and_retires_each_original_nonce() {
    let (game, rows, result) = trial_source(false, Fault::Native, true, Some(42));
    result.unwrap();
    let samples: Vec<_> = rows.iter().filter(|row| row["kind"] == "capacity").collect();
    assert_eq!(samples[0]["stage"], "opening");
    assert_eq!(samples.iter().filter(|row| row["stage"] == "crew").count(), 2);
    for row in samples {
        assert!(row["snapshot"]["at"]["map_ticks"].is_u64());
        assert_eq!(row["render_effects"]["particles"]["drawn"], 42);
    }
    assert_eq!(game.webs, 6);
    assert_eq!(game.stops, [1, 2]);
    assert_eq!(game.starts.len(), 2);
    for (i, p) in game.starts.iter().enumerate() {
        assert_eq!(p["native"]["commit"], 23 + i * 10);
        assert_eq!(p["native"]["generation"], 20 + i * 10);
        assert!(matches!(p["squad_size"].as_u64(), Some(10 | 12)));
        assert_eq!(p["arrivals"], json!([]));
    }
    let (game, _, result) = trial_source(false, Fault::MissingWebCommit, true, Some(42));
    assert!(result.unwrap_err().contains("missing native region commit"));
    assert!(game.starts.is_empty());
    assert_eq!(game.commits, 2);
}

fn trial(observe_only: bool, fault: Fault) -> (Game, Vec<Value>) {
    trial_mode(observe_only, fault, false)
}

fn trial_mode(observe_only: bool, fault: Fault, traversal: bool) -> (Game, Vec<Value>) {
    let (game, rows, outcome) = trial_result(observe_only, fault, traversal);
    outcome.unwrap();
    (game, rows)
}

fn trial_result(
    observe_only: bool,
    fault: Fault,
    traversal: bool,
) -> (Game, Vec<Value>, Result<(), String>) {
    trial_source(observe_only, fault, traversal, None)
}

fn trial_source(
    observe_only: bool,
    fault: Fault,
    traversal: bool,
    neural_seed: Option<u32>,
) -> (Game, Vec<Value>, Result<(), String>) {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        run_id: "trial".into(),
        dir: dir.path().to_owned(),
        observe_only,
        traversal,
        native: fault.native(),
        scripted: neural_seed.is_none(),
        neural_seed,
        ..Default::default()
    };
    let shared = Arc::new(Mutex::new(State::new(&config).unwrap()));
    let mut game = Game {
        shared: shared.clone(),
        tick: 0,
        elapsed_during_reveals: 0,
        handover: false,
        fresh_position: false,
        bytes: 0,
        staged: Vec::new(),
        webs: 0,
        commits: 0,
        starts: vec![],
        redirects: 0,
        observe_only,
        fault,
        paused_once: false,
        stops: vec![],
    };
    let (tx, _rx) = mpsc::sync_channel(1);
    let outcome = play::drive(&mut game, &shared, &config, tx, None);
    let text = fs::read_to_string(dir.path().join("incursion.jsonl")).unwrap();
    let rows = text
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    (game, rows, outcome)
}

#[test]
fn traversal_requires_an_empty_host_and_never_bypasses_a_rejection() {
    let (game, _, result) = trial_result(false, Fault::Occupied, true);
    assert!(result.unwrap_err().contains("zero Clankers"));
    assert_eq!(game.commits, 0);
    assert!(game.starts.is_empty());
    for fault in [Fault::RejectSecondStart, Fault::EndFirst("failed")] {
        let (game, rows, result) = trial_result(false, fault, true);
        assert!(result.unwrap_err().contains("traversal"));
        assert_eq!(game.starts.len(), 1);
        assert!(
            !rows
                .iter()
                .any(|r| r["why"] == "bypass_exit" || r["obs"]["encounter"]["phase"] == "bypass")
        );
    }
}

#[test]
fn observing_accepts_revisions_without_any_world_writes() {
    let (game, rows) = trial(true, Fault::None);
    assert_eq!(game.commits, 0);
    assert!(
        rows.iter()
            .any(|r| r["kind"] == "apply" && r["result"]["supersedes"] == 1)
    );
}

#[test]
fn dismount_revises_unseen_place_and_host_unlocks_exit() {
    let (game, rows) = trial(false, Fault::None);
    assert!(game.paused_once);
    assert_eq!(game.stops, [1, 2]);
    assert_eq!(game.commits, 3);
    assert_eq!(game.redirects, 0);
    assert_eq!(game.starts.len(), 2);
    assert_eq!(game.starts[0]["objective"], "deck");
    assert_eq!(game.starts[0]["squad_size"], 3);
    assert_eq!(game.starts[0]["sequence"], "either");
    assert_eq!(game.starts[0]["traversal"], false);
    assert_eq!(game.starts[0]["arrivals"].as_array().unwrap().len(), 4);
    assert_eq!(game.starts[1]["sequence"], "single");
    for row in rows
        .iter()
        .filter(|row| row["kind"] == "obs" && row["obs"]["index"] != 0)
    {
        let obs = &row["obs"];
        assert!(
            obs["tick"].as_u64().unwrap() >= obs["encounter"]["at"]["map_ticks"].as_u64().unwrap(),
            "the host start cannot be newer than the handover sample"
        );
    }
    let reveals = rows
        .iter()
        .filter(|r| r["kind"] == "reveal")
        .collect::<Vec<_>>();
    assert_eq!(reveals[0]["plan"]["design"]["kind"], "shore");
    assert_eq!(reveals[0]["decision"], 2);
    assert_eq!(reveals[1]["why"], "earned_exit");
    assert_eq!(reveals[1]["source"], "fallback");
}

#[test]
fn traversal_plays_both_relay_legs_without_arrivals_or_patrol_orders() {
    let (game, rows) = trial_mode(false, Fault::None, true);
    assert_eq!(game.starts.len(), 2);
    assert_eq!(game.starts[0]["sequence"], "relay");
    assert_eq!(game.starts[0]["squad_size"], 3);
    for start in &game.starts {
        assert_eq!(start["traversal"], true);
        assert_eq!(start["arrivals"], json!([]));
        assert!(!start["to_deck"].as_array().unwrap().is_empty());
    }
    assert_eq!(game.redirects, 0);
    assert!(
        rows.iter()
            .any(|r| r["kind"] == "reveal" && r["why"] == "earned_exit")
    );
}

#[test]
fn stop_during_frame_wait_keeps_the_acknowledged_reveal_and_retires_only_the_old_order() {
    for index in [1, 2] {
        let (game, rows, result) =
            trial_source(false, Fault::StopDuringFrameWait(index), true, Some(42));
        result.unwrap();
        assert_eq!(game.commits, index + 1);
        assert_eq!(game.starts.len(), index - 1);
        assert_eq!(game.stops, (1..index as u64).collect::<Vec<_>>());
        let reveals: Vec<_> = rows.iter().filter(|r| r["kind"] == "reveal").collect();
        assert_eq!(reveals.len(), index);
        let state = game.shared.lock().unwrap();
        assert_eq!(state.phase, "stopping");
        assert!(state.gate.queued.is_none() && state.push.is_none());
        for (i, reveal) in reveals.iter().enumerate() {
            assert_eq!(reveal["index"], i + 1);
            assert_eq!(reveal["plan"]["design"], state.info["history"][i]);
        }
        assert_eq!(reveals[index - 1]["revision"], state.info["revision"]);
        assert_eq!(reveals[index - 1]["source"], state.info["committed_by"]);
    }
}

#[test]
fn stop_during_rejection_never_uploads_or_opens_the_reserve() {
    let (game, rows) = trial(false, Fault::StopAtProbe);
    assert_eq!(game.commits, 1);
    assert_eq!(game.bytes, 0);
    assert!(game.starts.is_empty());
    assert!(!rows.iter().any(|r| r["kind"] == "reveal"));
}

#[test]
fn handover_pause_never_offers_the_previous_observation() {
    let (game, _) = trial(false, Fault::PauseAtReveal);
    assert!(game.paused_once);
    assert_eq!(game.commits, 2);
    assert_eq!(game.stops, [1]);
}

#[test]
fn retiring_a_revision_drops_queued_and_unanswered_stamps() {
    let mut gate = Gate::default();
    let obs = json!({"run":"trial","epoch":17,"tick":24,"can_plan":true});
    gate.observe(1, 2, 18, None, true, false);
    gate.observe(2, 2, 24, None, true, false);
    gate.submit("owner", &proposal(1, 2), &obs).unwrap();
    assert_eq!(gate.retire(3).unwrap().id, 1);
    assert!(gate.queued.is_none());
    assert!(gate.submit("owner", &proposal(2, 2), &obs).is_err());
    assert!(gate.submit("owner", &proposal(2, 3), &obs).is_err());
    gate.observe(3, 3, 24, None, true, false);
    assert_eq!(gate.submit("owner", &proposal(3, 3), &obs), Ok(2));
}

#[test]
fn rejected_publication_uses_checked_alternative() {
    let (game, rows) = trial(false, Fault::RejectFirst);
    assert_eq!(game.commits, 3);
    assert_eq!(game.starts[0]["squad_size"], 2);
    assert!(
        rows.iter()
            .any(|r| r["kind"] == "publish_error" && r["decision"] == 2)
    );
}

#[test]
fn refused_fallbacks_rebuild_the_slot_from_a_simpler_rung_and_the_run_goes_on() {
    // The proposal and the gorge reserve are both refused. The slot is
    // rebuilt from the next rung (the compact ridge) and the run carries on.
    let (game, rows, result) = trial_source(false, Fault::RejectPublishes(2), true, Some(42));
    result.unwrap();
    assert_eq!(game.starts.len(), 2);
    assert!(
        rows.iter()
            .any(|r| r["kind"] == "publish_error" && r["decision"].is_number())
    );
    let fallbacks: Vec<_> = rows.iter().filter(|r| r["kind"] == "fallback").collect();
    assert_eq!(fallbacks.len(), 2, "{fallbacks:?}");
    assert_eq!(
        (&fallbacks[0]["stage"], &fallbacks[0]["rung"], &fallbacks[0]["design"]["environment"]),
        (&json!("publish"), &json!(0), &json!("gorge"))
    );
    assert_eq!(
        (&fallbacks[1]["stage"], &fallbacks[1]["rung"], &fallbacks[1]["after"]),
        (&json!("published"), &json!(1), &json!(2))
    );
    let reveal = rows.iter().find(|r| r["kind"] == "reveal").unwrap();
    assert_eq!(reveal["source"], "fallback");
    assert_eq!(reveal["plan"]["design"]["environment"], "ridge");
    assert_eq!(reveal["plan"]["design"]["shape"], json!(([128u8; 8])));

    // Only when every rung is refused too does the run stop, and it says so.
    let tries = creative::FALLBACK_TRIES;
    let (game, rows, result) =
        trial_source(false, Fault::RejectPublishes(1 + tries as u8), true, Some(42));
    let error = result.unwrap_err();
    assert!(error.contains(&format!("{tries} fallbacks all failed")), "{error}");
    assert_eq!(game.commits, 1);
    let refused = rows
        .iter()
        .filter(|r| r["kind"] == "fallback" && r["stage"] == "publish")
        .count();
    assert_eq!(refused, tries);
}

#[test]
fn refused_second_encounter_retires_first_and_keeps_earned_exit() {
    let (game, rows) = trial(false, Fault::RejectSecondStart);
    assert_eq!(game.stops, [1]);
    assert_eq!(game.commits, 3);
    assert_eq!(
        game.shared.lock().unwrap().observation["encounter"]["phase"],
        "bypass"
    );
    assert!(
        rows.iter()
            .any(|r| r["kind"] == "reveal" && r["why"] == "earned_exit")
    );
}

#[test]
fn retired_patrol_does_not_strand_player_or_receive_duplicate_stop() {
    for phase in ["stopped", "failed", "inactive"] {
        let (game, rows) = trial(false, Fault::EndFirst(phase));
        assert_eq!(game.stops, [2]);
        assert_eq!(game.commits, 3);
        assert!(
            rows.iter()
                .any(|r| r["kind"] == "reveal" && r["why"] == "bypass_exit")
        );
    }
}

#[test]
fn defeated_patrol_keeps_its_control_and_a_rejected_successor_leaves_a_route() {
    let (game, rows) = trial(false, Fault::DefeatedThenRefused);
    assert_eq!(game.redirects, 0, "cannot order a defeated squad");
    assert_eq!(game.commits, 4);
    assert_eq!(
        game.stops,
        [1, 3],
        "retire each accepted encounter exactly once"
    );
    assert_eq!(game.starts[1]["index"], 3);
    let exits = rows
        .iter()
        .filter(|row| row["kind"] == "reveal")
        .map(|row| row["why"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(exits, ["canyon_exit", "earned_exit", "bypass_exit"]);
}

#[test]
fn compose_rejects_bad_dimensions_and_values_before_solving() {
    let row = json!([0.5, 0.5, 0, 0, 0, 0]);
    for signals in [
        json!([]),
        json!(vec![row.clone(); 5]),
        json!([[0, 0]]),
        json!([row, [0, 0, 0, 0, 0, 1.000000001]]),
        json!([[0, 0, 0, 0, -0.1, 0]]),
        json!([[0, 0, 0, 0, 0, "0"]]),
    ] {
        assert!(
            compose(&json!({"seed":42,"signals":signals}))
                .unwrap_err()
                .contains("signals")
        );
    }
    for seed in [json!(-1), json!(4294967296u64), json!(0.5), Value::Null] {
        assert!(
            compose(&json!({"seed":seed,"signals":[row]}))
                .unwrap_err()
                .contains("seed")
        );
    }
}

#[test]
fn seeded_openings_are_repeatable_and_cover_both_scales_and_enclosures() {
    let mut profiles = Vec::new();
    for seed in 0..128 {
        let (design, _) = creative::policy::opening(seed, 0);
        assert_eq!(design, creative::policy::opening(seed, 0).0);
        let profile = (design.exit, design.scale);
        if !profiles.contains(&profile) {
            profiles.push(profile);
        }
    }
    assert_eq!(profiles.len(), 4);
}

#[test]
fn composed_designs_replay_with_the_same_reports_and_only_accepted_history() {
    let result = compose(&json!({"seed":42,"signals":[
        [1,1,0,0,0,0],[0.5,0.3,0.7,0,1,0],[0.5,0.3,0.7,1,0,0],[0,1,0,0,0,0]
    ]}))
    .unwrap();
    let journey = result["journey"].as_array().unwrap();
    assert_eq!(journey.len(), 4);
    let (canyon, _) = creative::opening(42).unwrap();
    assert_eq!(result["opening"], canyon.report);
    let replay = geometry(0, Some(&result["opening"]["design"]), None).unwrap();
    let mut report = canyon.report.clone();
    report.as_object_mut().unwrap().remove("policy");
    report.as_object_mut().unwrap().remove("rejections");
    assert_eq!(replay["report"], report);
    assert!(geometry(0, Some(&json!({})), None).is_err());
    let mut patches = canyon.patches.len() as u64;
    let mut instances = canyon.instances.len() as u64;
    for (i, leg) in journey.iter().enumerate() {
        assert_eq!(leg["index"], i + 1);
        assert_eq!(leg["policy"]["history_len"], i.max(1));
        assert_eq!(leg["attempt"], leg["rejections"].as_array().unwrap().len());
        assert_eq!(leg["seam_checked"], true);
        let design = &leg["plan"]["design"];
        assert_eq!(design["shape"].as_array().unwrap().len(), 8);
        let replay = geometry(i as u32 + 1, Some(design), None).unwrap();
        assert_eq!(replay["report"], leg["report"]);
        patches += replay["report"]["patches"].as_u64().unwrap();
        instances += replay["report"]["instances"].as_u64().unwrap();
    }
    // Each leg publishes 48 mainland patches. At most one raises an
    // island, a square of 2, 3 or 4 patches a side beyond them.
    let mut islands = 0;
    for leg in journey {
        let extra = leg["report"]["patches"].as_u64().unwrap() - 48;
        if leg["plan"]["design"]["environment"] == "island" {
            assert!([4, 9, 16].contains(&extra), "island patches {extra}");
            islands += extra;
        } else {
            assert_eq!(extra, 0);
        }
    }
    assert!(islands <= 16);
    assert_eq!(patches, 240 + islands);
    assert!(instances <= 1024);
    assert_eq!(
        result["counts"],
        json!({"patches":patches,"instances":instances})
    );
}

#[test]
fn neural_traversal_revises_through_the_gate_and_remembers_only_publications() {
    let config = Config {
        neural_seed: Some(42),
        traversal: true,
        ..Default::default()
    };
    assert!(matches!(brain::start(&config), Err(e) if e.contains("without a session")));
    let (_, _, result) = trial_source(false, Fault::None, false, Some(42));
    assert!(result.unwrap_err().contains("traversal"));
    for fault in [Fault::None, Fault::RejectFirst] {
        let (game, rows, result) = trial_source(false, fault, true, Some(42));
        result.unwrap();
        assert_eq!(game.redirects, 0);
        assert_eq!(game.starts.len(), 2);
        assert!(
            game.starts
                .iter()
                .all(|s| s["traversal"] == true && s["arrivals"] == json!([]))
        );
        assert!(
            rows.iter()
                .all(|r| r["kind"] != "session" && r["kind"] != "push")
        );
        assert!(rows.iter().any(|r| r["kind"] == "proposal"
            && r["policy"]["signals"] == json!([1.0, 1.0, 0.0, 0.0, 0.0, 0.0])));
        assert!(rows.iter().any(|r| r["kind"] == "apply"
            && r["source"] == "neural"
            && r["result"]["supersedes"].is_number()));
        let mut history = Vec::<Value>::new();
        for row in rows {
            match row["kind"].as_str() {
                Some("reveal") => {
                    let backup = fault == Fault::RejectFirst && history.is_empty();
                    assert_eq!(row["source"], if backup { "fallback" } else { "neural" });
                    let design = &row["plan"]["design"];
                    assert!(design["environment"].is_string());
                    if backup {
                        assert_eq!(design["environment"], "gorge");
                        assert_eq!(design["shape"], json!(([128u8; 8])));
                    }
                    history.push(row["plan"]["design"].clone());
                }
                Some("obs") => assert_eq!(row["obs"]["history"], json!(history)),
                Some("proposal") => assert_eq!(row["policy"]["history_len"], history.len().max(1)),
                _ => {}
            }
        }
        assert_eq!(history.len(), 2);
        let islands: usize = history.iter().map(island_extra).sum();
        assert_eq!(
            game.shared.lock().unwrap().info["journey_counts"]["patches"],
            144 + islands
        );
    }
}

#[test]
fn incursion_waits_through_a_cold_frame_on_the_same_request() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    // No 17-second sleep: the real deadline covers the observed 16.985 s
    // stall, and the fixture deliberately splits the first map reply.
    assert!(GAME_REPLY_TIMEOUT > Duration::from_millis(16_985));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = Endpoint::Tcp(listener.local_addr().unwrap().to_string());
    let host = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut game = BufReader::new(socket);
        for (id, method) in [(1, "session.methods"), (2, "edit.map")] {
            let mut line = String::new();
            game.read_line(&mut line).unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(request["id"], id);
            assert_eq!(request["method"], method);
            if id == 1 {
                game.get_mut()
                    .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":[\"edit.map\"]}\n")
                    .unwrap();
            } else {
                game.get_mut()
                    .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,")
                    .unwrap();
                thread::sleep(Duration::from_millis(50));
                game.get_mut()
                    .write_all(b"\"result\":{\"epoch\":17}}\n")
                    .unwrap();
            }
        }
        let mut line = String::new();
        assert_eq!(game.read_line(&mut line).unwrap(), 0);
    });
    let dir = tempfile::tempdir().unwrap();
    let task = Arc::new(Mutex::new(
        State::new(&Config {
            dir: dir.path().to_owned(),
            ..Default::default()
        })
        .unwrap(),
    ));
    with_game(&endpoint.into(), &task, |mut link| {
        assert!(link.has("edit.map"));
        assert_eq!(link.call("edit.map", json!({}))?["epoch"], 17);
        Ok(())
    })
    .unwrap();
    assert!(task.lock().unwrap().stop_timer.is_none());
    host.join().unwrap();
}

#[test]
fn incursion_timeout_refuses_further_writes() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = Endpoint::Tcp(listener.local_addr().unwrap().to_string());
    let (mut link, shutdown) = ClientLink::incursion(&endpoint, Duration::from_millis(50)).unwrap();
    let (socket, _) = listener.accept().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut game = BufReader::new(socket);
    let error = link.call("edit.map", json!({})).unwrap_err();
    assert!(
        error.contains("edit.map: Incursion socket timed out"),
        "{error}"
    );
    let error = link.call("world.region.set", json!({})).unwrap_err();
    assert!(error.contains("connection expired"), "{error}");
    drop(link);
    drop(shutdown);
    let mut line = String::new();
    game.read_line(&mut line).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap()["method"],
        "edit.map"
    );
    assert_eq!(game.read_line(&mut line).unwrap(), 0);
}

#[test]
fn incursion_stop_interrupts_stalled_discovery_and_disarms_on_completion() {
    use std::net::TcpListener;
    assert!(STOP_GRACE < Duration::from_secs(7));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = Endpoint::Tcp(listener.local_addr().unwrap().to_string());
    let (mut link, shutdown) = ClientLink::incursion(&endpoint, Duration::from_secs(3)).unwrap();
    let (_socket, _) = listener.accept().unwrap();
    let (tx, rx) = mpsc::channel();
    tx.send(()).unwrap();
    let worker = thread::spawn(move || watch_stop(rx, shutdown, Duration::from_millis(50)));
    let error = link.discover().unwrap_err();
    assert!(error.starts_with("session.methods:"), "{error}");
    assert!(!error.contains("timed out"), "{error}");
    worker.join().unwrap();
    drop(tx);

    let (mut link, shutdown) = ClientLink::incursion(&endpoint, Duration::from_secs(3)).unwrap();
    let (mut socket, _) = listener.accept().unwrap();
    let (tx, rx) = mpsc::channel();
    tx.send(()).unwrap();
    drop(tx);
    watch_stop(rx, shutdown, STOP_GRACE);
    socket
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":[]}\n")
        .unwrap();
    link.discover().unwrap();
}

#[test]
fn feedback_targets_only_acknowledged_visible_actions() {
    let info = json!({"run":"play-12-34","index":1,"seed":42});
    let action = |kind, result: Value| {
        visible_action(
            &info,
            &json!({"kind":kind,"tick":100,"elapsed_ms":125,
            "index":2,"decision":8,"result":result}),
        )
    };
    assert!(action("proposal", Value::Null).is_none());
    assert!(action("apply", json!({"action":"plan"})).is_none());
    assert!(action("apply", Value::Null).is_none());
    assert!(action("portal", Value::Null).is_none());
    assert_eq!(action("canyon", Value::Null).unwrap()["index"], 0);
    let shown = action("reveal", Value::Null).unwrap();
    assert_eq!(shown["index"], 2);
    assert_eq!(shown["run"], "play-12-34");
    assert_eq!(shown["elapsed_ms"], 125);
    let returned = visible_action(&info, &json!({
        "kind":"revisit","index":5,"site":2,"tick":800,"elapsed_ms":27000
    })).unwrap();
    assert_eq!(returned["index"], 2);
    assert_ne!(returned["tick"], shown["tick"]);
    let alert = action("apply", json!({"action":"redirect"})).unwrap();
    assert_eq!(alert["kind"], "redirect");
    assert_eq!(alert["index"], 1);
}
