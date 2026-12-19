//! The session brain seam. A `rush` run's decisions come from a brain the
//! host supplies ([`BrainFactory`], Studio's Rush conversation); a
//! `scripted` run uses the reproducible [`Fixture`] here. Only the
//! run-bound socket can submit a model decision; conversation text never
//! becomes an act.
use super::Config;
use serde_json::{Value, json};
use std::sync::Arc;

/// One conversation for one run, driven from the run's brain thread.
pub trait Brain: Send {
    /// The session's id for the trace.
    fn session(&self) -> String;
    /// No turn is in flight: the next observation may go.
    fn ready(&self) -> bool;
    fn push(&mut self, observation: &Value) -> Result<(), String>;
    /// Reads the session's events; an error ends the session.
    fn poll(&mut self) -> Result<(), String>;
    /// A decision this brain made itself, applied as `scripted`.
    fn take_scripted(&mut self) -> Option<Value> {
        None
    }
}

/// Starts a [`Brain`] for a `rush` run, after the first game sample.
pub trait BrainFactory: Send + Sync {
    fn start(&self, config: &Config) -> Result<Box<dyn Brain>, String>;
}

/// A [`BrainFactory`] in a [`Config`].
#[derive(Clone)]
pub struct BrainSource(pub Arc<dyn BrainFactory>);

impl BrainSource {
    pub fn new(factory: impl BrainFactory + 'static) -> Self {
        Self(Arc::new(factory))
    }
}

impl std::fmt::Debug for BrainSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BrainSource")
    }
}

/// The brain a run gets: the fixture for `scripted`, the host's for `rush`.
pub(super) fn start(config: &Config) -> Result<Box<dyn Brain>, String> {
    if config.neural_seed.is_some() {
        return Err("The neural Director runs locally without a session".into());
    }
    if config.scripted {
        return Ok(Box::new(Scripted::default()));
    }
    config
        .brain
        .as_ref()
        .ok_or("Incursion needs a Studio session for source rush")?
        .0
        .start(config)
}

/// The fixture as a brain: always ready, answering each push at once.
#[derive(Default)]
pub struct Scripted {
    fixture: Fixture,
    queued: Option<Value>,
}

impl Brain for Scripted {
    fn session(&self) -> String {
        "scripted".to_owned()
    }

    fn ready(&self) -> bool {
        true
    }

    fn push(&mut self, observation: &Value) -> Result<(), String> {
        self.queued = self.fixture.respond(observation);
        Ok(())
    }

    fn poll(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn take_scripted(&mut self) -> Option<Value> {
        self.queued.take()
    }
}

/// Reproducible socket-free input for the same decision gate and worker.
/// Each place gets a first proposal, at most two revisions and a redirect.
/// Reserve the final revision for a visit after boarding and dismounting.
#[derive(Default)]
pub struct Fixture {
    index: Option<u64>,
    plans: u8,
    driving: Option<bool>,
    redirected: bool,
    visit: Option<u64>,
}

impl Fixture {
    pub fn respond(&mut self, obs: &Value) -> Option<Value> {
        let index = obs["index"].as_u64()?;
        if index > u64::from(super::place::MAX_INDEX) || obs["player"]["dead"] == true {
            return None;
        }
        if self.index != Some(index) {
            *self = Self {
                index: Some(index),
                ..Self::default()
            };
        }
        let driving = obs["player"]["in_vehicle"].as_bool()?;
        let visit = &obs["visit"];
        let mut body = if let Some(id) = visit["id"].as_u64() {
            if self.visit == Some(id) || !visit["response"].is_null() {
                return None;
            }
            self.visit = Some(id);
            let returning = visit["revisits"].as_u64()? > 0;
            if returning && obs["can_redirect"] == true && !self.redirected {
                self.redirected = true;
                json!({"action":"redirect","target":visit["zone"],
                    "reason":"A return in view of the patrol offers a warned diversion from its post."})
            } else if obs["can_plan"] == true && self.plans < 3 {
                self.plans += 1;
                self.driving = Some(driving);
                let high = matches!(visit["zone"].as_str(), Some("deck" | "rim"));
                let south = obs["player"]["position"][1].as_f64()? < 0.;
                json!({"action":"plan","design":{"kind":"shore","side":if south {"south"} else {"north"},
                    "approach":"split","scale":"wide","exit":"pass"},"squad_size":1,
                    "objective":if high {"deck"} else {"yard"},"target":if high {"yard"} else {"deck"},
                    "sequence":if returning {"relay"} else {"either"},
                    "reason":format!("Carry the {} visit into the next shore approach with a choice of paths.",visit["zone"].as_str()?)})
            } else {
                json!({"action":"wait","reason":"Leave this stop quiet and keep the existing plan."})
            }
        } else if obs["can_plan"] == true && self.plans < 2 && self.driving != Some(driving) {
            self.plans += 1;
            self.driving = Some(driving);
            if driving {
                json!({"action":"plan","design":{"kind":"freight","side":"north","approach":"split",
                    "scale":"wide","exit":"tunnel"},"squad_size":2,"target":"yard","objective":"deck",
                    "reason":"Scripted vehicle fixture opens a wide freight yard with a deck objective."})
            } else {
                json!({"action":"plan","design":{"kind":"landing","side":"south","approach":"switchback",
                    "scale":"compact","exit":"pass"},"squad_size":1,"target":"deck","objective":"yard",
                    "reason":"Scripted walking fixture brings the lower objective closer."})
            }
        } else {
            return None;
        };
        for name in ["run", "epoch", "revision", "observation"] {
            body[name] = obs[name].clone();
        }
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scripted_fixture_reserves_a_revision_for_a_visit_after_driving_and_dismounting() {
        let mut brain = start(&Config {
            scripted: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(brain.session(), "scripted");
        let mut obs = json!({"run":"match-a","epoch":5,"revision":1,"observation":9,"index":0,
            "player":{"dead":false,"in_vehicle":true},"can_plan":true,"can_redirect":false});
        for (i, driving) in [false, true, false].into_iter().enumerate() {
            obs["player"]["in_vehicle"] = json!(driving);
            obs["observation"] = json!(9 + i);
            brain.push(&obs).unwrap();
            if i == 2 {
                assert!(brain.take_scripted().is_none());
                break;
            }
            let act = brain.take_scripted().unwrap();
            assert_eq!(act["observation"], obs["observation"]);
            assert_eq!(
                act["design"]["kind"],
                if driving { "freight" } else { "landing" }
            );
            let _: super::super::gate::Request = serde_json::from_value(act).unwrap();
            brain.push(&obs).unwrap();
            assert!(brain.take_scripted().is_none());
        }
        obs["observation"] = json!(12);
        obs["player"]["position"] = json!([337, 17, 7.5]);
        obs["visit"] = json!({"id":30,"zone":"deck","revisits":0});
        brain.push(&obs).unwrap();
        let plan = brain.take_scripted().unwrap();
        assert_eq!(plan["design"]["kind"], "shore");
        assert_eq!(plan["sequence"], "either");
        obs["visit"] = Value::Null;
        obs["can_redirect"] = json!(true);
        obs["encounter"] = json!({"target":"yard"});
        brain.push(&obs).unwrap();
        assert!(brain.take_scripted().is_none());
        obs["visit"] = json!({"id":31,"zone":"deck","revisits":1});
        brain.push(&obs).unwrap();
        let act = brain.take_scripted().unwrap();
        assert_eq!(act["action"], "redirect");
        assert_eq!(act["target"], "deck");
        brain.push(&obs).unwrap();
        assert!(brain.take_scripted().is_none());
    }

    #[test]
    fn visits_can_change_the_next_order_or_leave_the_place_quiet() {
        let mut fixture = Fixture::default();
        let mut obs = json!({"index":1,"can_plan":true,"can_redirect":false,
            "player":{"dead":false,"in_vehicle":false,"position":[10,-20,7]},
            "visit":{"id":1,"zone":"deck","revisits":0}});
        let act = fixture.respond(&obs).unwrap();
        assert_eq!(act["sequence"], "either");
        assert_eq!(act["objective"], "deck");
        assert_eq!(act["design"]["side"], "south");
        assert!(fixture.respond(&obs).is_none());
        obs["visit"] = json!({"id":2,"zone":"yard","revisits":1});
        let act = fixture.respond(&obs).unwrap();
        assert_eq!(act["sequence"], "relay");
        assert_eq!(act["objective"], "yard");
        obs["can_plan"] = json!(false);
        obs["visit"]["id"] = json!(3);
        assert_eq!(fixture.respond(&obs).unwrap()["action"], "wait");
    }

}
