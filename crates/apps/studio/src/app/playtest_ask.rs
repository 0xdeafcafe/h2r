//! What the next playtest is asked to be, and the one the page started
//! (docs/apps/studio/playtest.md). The page asks through `playtest.run`,
//! `playtest.status` and `playtest.cancel`, as an agent does, so there is one
//! runner and its result is the one on show.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use studio_proto::method as m;

use super::App;
use super::playtest::{DEFAULT_BOTS, Films, SCRIPT, SUPERBOUNCE};

/// How often a run in hand is asked how it stands.
const LOOK: Duration = Duration::from_millis(600);
/// And while its matches have not begun: each look takes it a step on.
const STEP: Duration = Duration::from_millis(100);

pub struct Ask {
    /// What is played; none is every game type the level is ready for, and
    /// [`SCRIPT`] the script in the rules editor.
    pub game_type: Option<String>,
    pub seeds: u32,
    pub minutes: u32,
    pub bots: u32,
    /// Which matches leave a film to be watched from.
    pub films: Films,
    request: Option<(&'static str, Value)>,
    watching: Option<String>,
    /// The matches of the watched run have not begun.
    preparing: bool,
    looked: Option<Instant>,
}

impl Default for Ask {
    fn default() -> Self {
        Self { game_type: None, seeds: 8, minutes: 2, bots: DEFAULT_BOTS, films: Films::default(), request: None, watching: None, preparing: false, looked: None }
    }
}

impl Ask {
    /// The parameters of `playtest.run` it comes to. Of the presets, probe
    /// plays the first ready game type alone.
    pub fn params(&self) -> Value {
        let mut p = json!({"seeds": self.seeds, "minutes": self.minutes, "bots": self.bots});
        match self.game_type.as_deref() {
            Some(SCRIPT) => p["script"] = json!("open"),
            Some(name) => p["game_types"] = json!([name]),
            None => p["preset"] = json!("standard"),
        }
        if self.films != Films::default() {
            p["films"] = json!(self.films.name());
        }
        p
    }

    /// Practice on the level's superbounces, not a match.
    pub fn practice(&self) -> bool {
        self.game_type.as_deref() == Some(SUPERBOUNCE)
    }

    pub fn run(&mut self) {
        self.request = Some((m::PLAYTEST_RUN, self.params()));
    }

    pub fn stop(&mut self, run: &str) {
        self.request = Some((m::PLAYTEST_CANCEL, json!({"run": run})));
    }

    /// Puts the result of one of `run`'s game types on show.
    pub fn show(&mut self, run: &str, game_type: &str) {
        self.request = Some((m::PLAYTEST_RESULT, json!({"run": run, "game_type": game_type})));
    }

    /// Goes over one match of `run` in the World.
    pub fn watch(&mut self, run: &str, id: &str) {
        self.request = Some((m::PLAYTEST_WATCH, json!({"run": run, "match": id})));
    }

    /// What to call next: what was asked for, else a look at the run in hand
    /// when one is due. `on_show` is the run whose result is on show: a
    /// newer one, an agent's, takes over.
    fn next(&mut self, on_show: &str, now: Instant) -> Option<(&'static str, Value)> {
        let request = self.request.take().or_else(|| {
            let id = self.watching.as_ref()?;
            let gap = if self.preparing { STEP } else { LOOK };
            if self.looked.is_some_and(|at| now.duration_since(at) < gap) {
                return None;
            }
            if on_show != id && !self.preparing {
                self.watching = None;
                return None;
            }
            Some((m::PLAYTEST_STATUS, json!({"run": id})))
        })?;
        self.looked = Some(now);
        Some(request)
    }

    /// Looks at `run` until it ends, whoever asked for it: its matches begin
    /// only as it is looked at.
    pub fn follow(&mut self, run: &str) {
        self.watching = Some(run.to_owned());
        self.preparing = true;
    }

    fn answered(&mut self, method: &str, answer: &Value) {
        if matches!(method, m::PLAYTEST_RUN | m::PLAYTEST_STATUS) {
            self.preparing = answer["preparing"].is_string();
        }
        if method == m::PLAYTEST_RUN {
            self.watching = answer["run"].as_str().map(str::to_owned);
        } else if !matches!(method, m::PLAYTEST_RESULT | m::PLAYTEST_WATCH) && answer["state"] != "running" {
            self.watching = None;
        }
    }
}

/// Once a frame: what the page asked for, made as the call `call` makes.
pub fn serve(app: &mut App, mut call: impl FnMut(&mut App, &'static str, Value) -> Result<Value, String>) {
    let on_show = app.playtest.run.clone();
    let Some((method, params)) = app.playtest_ask.next(&on_show, Instant::now()) else { return };
    match call(app, method, params) {
        Ok(answer) => app.playtest_ask.answered(method, &answer),
        Err(why) => {
            // The run goes on when one of its matches cannot be watched.
            if method != m::PLAYTEST_WATCH {
                app.playtest_ask.watching = None;
            }
            app.error(why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_asks_for_every_ready_type_unless_one_is_picked() {
        let mut ask = Ask::default();
        assert_eq!(ask.params(), json!({"preset": "standard", "seeds": 8, "minutes": 2, "bots": 4}));
        ask.game_type = Some(SUPERBOUNCE.into());
        assert!(ask.practice());
        assert_eq!(ask.params(), json!({"game_types": [SUPERBOUNCE], "seeds": 8, "minutes": 2, "bots": 4}));
        ask.game_type = Some(SCRIPT.into());
        assert_eq!(ask.params(), json!({"script": "open", "seeds": 8, "minutes": 2, "bots": 4}));
        ask.films = Films::All;
        assert_eq!(ask.params()["films"], "all");
    }

    #[test]
    fn a_match_that_is_watched_leaves_the_run_in_hand() {
        let mut ask = Ask { watching: Some("r1".into()), ..Ask::default() };
        ask.watch("r1", "slayer-s1");
        assert_eq!(ask.next("r1", Instant::now()), Some((m::PLAYTEST_WATCH, json!({"run": "r1", "match": "slayer-s1"}))));
        ask.answered(m::PLAYTEST_WATCH, &json!({"watching": {"match": "slayer-s1"}}));
        assert_eq!(ask.watching.as_deref(), Some("r1"));
    }

    #[test]
    fn a_run_is_asked_for_then_looked_at_until_it_ends() {
        let mut app = App::new();
        let mut calls = Vec::new();
        serve(&mut app, |_, method, _| {
            calls.push(method);
            Ok(Value::Null)
        });
        assert!(calls.is_empty(), "nothing is asked for by itself");

        app.playtest_ask.run();
        serve(&mut app, |app, method, _| {
            calls.push(method);
            app.playtest.run = "r1".into();
            Ok(json!({"run": "r1"}))
        });
        serve(&mut app, |_, _, _| panic!("too soon to look again"));
        let later = Instant::now() + LOOK;
        assert_eq!(app.playtest_ask.next("r1", later).map(|c| c.0), Some(m::PLAYTEST_STATUS));
        app.playtest_ask.answered(m::PLAYTEST_STATUS, &json!({"state": "done"}));
        assert_eq!(app.playtest_ask.next("r1", later + LOOK), None);
        assert_eq!(calls, [m::PLAYTEST_RUN]);
    }

    #[test]
    fn a_newer_run_is_left_alone() {
        let mut ask = Ask::default();
        ask.answered(m::PLAYTEST_RUN, &json!({"run": "r1"}));
        assert_eq!(ask.next("r2", Instant::now()), None);
        assert!(ask.watching.is_none());
    }
}
