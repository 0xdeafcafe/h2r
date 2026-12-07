//! Optional game features advertised by the current pairing's `session.methods`.

use std::collections::HashSet;

use agent_proto::{RpcError, editor, hot, live, method, sim};
use serde_json::Value;

use super::{App, Conn, Play};

const FEATURES: &[(&str, &str)] = &[
    (method::CLAIM, "Taking game control"),
    (method::RELEASE, "Releasing game control"),
    (method::PAUSE, "Pausing the game"),
    (method::RESUME, "Resuming the game"),
    (method::STEP, "Stepping the game"),
    (hot::method::EDIT_MAP, "Checking the game's map identity"),
    (hot::method::EDIT_CHANGES, "Checking the edit journal"),
    (hot::method::EDIT_BATCH, "Sending field edits"),
    (hot::method::EDIT_REVERT, "Reverting edits in the game"),
    (hot::method::EDIT_GET, "Taking a placement value from the game"),
    (hot::method::EDIT_READ, "Taking tag bytes from the game"),
    (live::SUBSCRIBE, "Showing live objects and players"),
    (live::STATUS, "Refreshing stream counters and map identity"),
    (sim::method::STATE_SET, "Moving the player to an editor position"),
    (sim::method::MAP_RELOAD, "Loading a play copy in the running game"),
    (sim::method::OBJECT_SET, "Moving a placement’s live object"),
    (sim::method::OBJECT_DELETE, "Deleting a placement’s live object"),
    (sim::method::OBJECT_RESPAWN, "Respawning an edited placement"),
    (editor::method::LINK, "Showing the editor link in the game"),
    (editor::method::MARKS, "Marking the editor selection in the game"),
    (editor::method::FOCUS, "Focusing the game window"),
];

/// The calls that carry placement edits into the running level.
const LIVE_EDITS: &[&str] = &[
    sim::method::MAP_RELOAD,
    sim::method::OBJECT_SET,
    sim::method::OBJECT_DELETE,
    sim::method::OBJECT_RESPAWN,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Controls {
    pub pause: Option<&'static str>,
    pub resume: Option<&'static str>,
    pub step: Option<&'static str>,
}

impl Controls {
    pub(crate) fn can_toggle_pause(self, paused: bool) -> bool {
        if paused {
            self.resume.is_none()
        } else {
            self.pause.is_none()
        }
    }
}

impl Play {
    pub(super) fn controls(&self) -> Controls {
        let shared = if !self.is_paired() {
            Some("pair with a game first")
        } else if self.methods.is_none() {
            Some("waiting for the game's method list")
        } else if !self.controller && !self.has_method(method::CLAIM) {
            Some("the game does not offer session.claim")
        } else if !self.controller && !self.has_method(method::RELEASE) {
            // A new claim must be releasable on this connection.
            Some("the game does not offer session.release")
        } else {
            None
        };
        let reason = |name, missing| shared.or_else(|| (!self.has_method(name)).then_some(missing));
        Controls {
            pause: reason(method::PAUSE, "the game does not offer session.pause"),
            resume: reason(method::RESUME, "the game does not offer session.resume"),
            step: reason(method::STEP, "the game does not offer session.step"),
        }
    }

    pub(super) fn has_method(&self, name: &str) -> bool {
        self.methods
            .as_ref()
            .is_some_and(|methods| methods.contains(name))
    }

    pub(super) fn require_method(&self, name: &str) -> Result<(), String> {
        if self.methods.is_none() {
            return Err("waiting for the game's method list".into());
        }
        if !self.has_method(name) {
            return Err(format!("the game does not offer {name}"));
        }
        Ok(())
    }

    /// The pill menu's lines (`play::notes`): the calls the engine build
    /// lacks as one quiet line, what waits on the live view, and the
    /// presence leases' own (a timeout, a refusal).
    pub(super) fn notes(&self) -> super::notes::Notes {
        use super::notes::{Note, NoteKind, Notes, missing_line};
        let mut notes = Notes::default();
        if self.is_paired() && self.methods.is_some() {
            let missing: Vec<&str> = FEATURES
                .iter()
                .filter(|(method, _)| !self.has_method(method))
                .map(|(method, _)| *method)
                .collect();
            if !missing.is_empty() {
                let only_live_edits = missing.iter().all(|m| LIVE_EDITS.contains(m));
                let tip = FEATURES
                    .iter()
                    .filter(|(method, _)| missing.contains(method))
                    .map(|(_, feature)| *feature)
                    .collect::<Vec<_>>()
                    .join("; ");
                notes.push(Note {
                    kind: NoteKind::Missing,
                    line: missing_line(only_live_edits).into(),
                    tip: Some(format!("Not in this engine build: {tip}")),
                });
            }
            if self.objects.waiting_for_sample.is_some() {
                notes.push(Note {
                    kind: NoteKind::Waiting,
                    line: "Object edits wait for the live view of this scenario".into(),
                    tip: None,
                });
            }
        }
        self.presence.notes(&mut notes);
        notes
    }

    /// Send the leases again after the engine didn't answer.
    pub fn retry_presence(&mut self) {
        self.presence.retry();
    }

    /// Whether the engine build streams live objects (the aim row needs it).
    pub(super) fn can_sample(&self) -> bool {
        self.methods.is_none() || self.has_method(live::SUBSCRIBE)
    }

    pub(super) fn unavailable_features(&self) -> Vec<String> {
        if !self.is_paired() || self.methods.is_none() {
            return Vec::new();
        }
        FEATURES
            .iter()
            .filter(|(method, _)| !self.has_method(method))
            .map(|(method, feature)| format!("{feature} requires {method}."))
            .chain(self.objects.waiting_for_sample.map(str::to_owned))
            .collect()
    }

    pub(super) fn received_methods(&mut self, app: &mut App, result: Result<Value, RpcError>) {
        let methods = match result {
            Ok(value) => serde_json::from_value(value).unwrap_or_else(|_| {
                app.error("session.methods returned an unreadable method list");
                HashSet::new()
            }),
            Err(e) => {
                app.error(format!("session.methods: {e}"));
                HashSet::new()
            }
        };
        self.methods = Some(methods);
        if self.has_method(live::SUBSCRIBE) {
            if app.pairing.mirror.is_none() {
                app.pairing.mirror = self.endpoint().cloned()
                    .map(super::stream::Stream::open)
                    .map(std::sync::Arc::new);
            }
        } else {
            app.pairing.drop_stream();
        }
        // The Game panel's picture; one that is over (the game restarted
        // behind the same socket) is opened again.
        if self.has_method(agent_proto::picture::OPEN) {
            if app.pairing.picture.as_ref().is_none_or(super::picture::Picture::dead) {
                app.pairing.picture = self.endpoint().cloned().map(super::picture::Picture::open);
            }
        } else {
            app.pairing.picture = None;
        }
        // A status-only host can reconnect, but cannot verify retained edits.
        if !self.has_method(hot::method::EDIT_MAP)
            && matches!(self.conn, Conn::Reconnecting { .. })
        {
            self.conn = Conn::Connected;
            self.enter_view();
            self.playtest_consent = false;
            self.edits.own_start = false;
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use agent_proto::{Endpoint, method, sim::SessionKind};
    use serde_json::json;

    use super::*;
    use crate::app::Action;
    use crate::play::notes;
    use crate::play::link::{Event, Purpose};
    use crate::play::testing::{Temp, fake};
    use crate::play::Apply;

    #[test]
    fn mirror_waits_for_an_advertised_subscription() {
        let game = fake::Game::start("advertised-stream", "example", SessionKind::Local);
        let mut play = Play::new();
        let mut app = App::new();
        play.retry = Some(Endpoint::Unix(game.path.clone()));
        play.on_event(&mut app, Event::Connected);
        assert!(app.pairing.mirror.is_none());

        play.received_methods(&mut app, Ok(json!([live::STATUS])));
        assert!(app.pairing.mirror.is_none());
        assert!(
            play.link_view(&app)
                .unavailable
                .iter()
                .any(|reason| reason.contains(live::SUBSCRIBE))
        );

        play.received_methods(&mut app, Ok(json!([live::SUBSCRIBE])));
        assert!(app.pairing.mirror.is_some());
        assert!(!play.has_method(live::STATUS));
    }

    #[test]
    fn missing_methods_disable_only_the_features_that_need_them() {
        let temp = Temp::new("partial-methods");
        let game = fake::Game::start("partial-methods", "example", SessionKind::Local);
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        let mut play = Play::new();
        fake::pair_for_view(&mut play, &mut app, &game);

        let mut methods = play.methods.clone().unwrap();
        assert!(methods.remove(hot::method::EDIT_BATCH));
        play.received_methods(&mut app, Ok(json!(methods)));
        assert!(play.map_refusal(&app).is_none());
        assert!(play.session_refusal(&app).is_none());
        let why = play.apply_edits(&mut app, Apply::Send).unwrap_err();
        assert!(why.contains(hot::method::EDIT_BATCH));
        assert!(play.has_method(sim::method::MAP_RELOAD));

        let journals = Arc::new(AtomicUsize::new(0));
        let requests = Arc::clone(&journals);
        game.agent
            .add_method(hot::method::EDIT_CHANGES, agent::Access::Read, move |_| {
                requests.fetch_add(1, Ordering::Relaxed);
                Ok(json!({"changes":[]}))
            });
        // The identity is available on this host, the journal and teleport are not.
        play.received_methods(&mut app, Ok(json!([hot::method::EDIT_MAP, "fixture.ping"])));
        assert!(play.has_method("fixture.ping"));
        assert!(play.map_refusal(&app).is_none());
        for (action, method) in [
            (Apply::Send, hot::method::EDIT_CHANGES),
            (Apply::Revert, hot::method::EDIT_REVERT),
        ] {
            let why = play.apply_edits(&mut app, action).unwrap_err();
            assert!(why.contains(method), "{why}");
        }
        play.edits.journal_ready = false;
        play.teleport(&mut app, [1., 2., 3.]);
        assert!(app.status().unwrap().text().contains(sim::method::STATE_SET));

        // One poll with edit.map available exercises the journal gate.
        let poll = serde_json::to_value(play.status.as_ref().unwrap()).unwrap();
        play.on_event(&mut app, Event::Poll(poll.clone()));
        let epoch = play.edits.epoch.unwrap();
        let identity = json!({
            "name":"example", "epoch":epoch, "checksum":app.session.source_checksum(),
            "scenario":fake::SCNR, "session":{"kind":"local","writes":true}
        });
        play.edit_map(&mut app, Ok(identity));
        assert!(!play.edits.journal_ready);
        play.received_methods(&mut app, Ok(json!([])));
        play.on_event(&mut app, Event::Poll(poll));
        assert!(!play.edits.map_requested);
        assert!(play.map_refusal(&app).unwrap().contains(hot::method::EDIT_MAP));

        // The reply on the same control connection follows every earlier call.
        play.call(method::STATUS, Value::Null, Purpose::Other);
        fake::until(&mut play, &mut app, "control connection barrier", |_, app| {
            app.log()
                .iter()
                .any(|line| line.status.text().starts_with("session.status:"))
        });
        assert_eq!(journals.load(Ordering::Relaxed), 0);
        assert!(game.calls(sim::method::STATE_SET).is_empty());
    }

    fn paired() -> (Play, App, fake::Game) {
        let game = fake::Game::start("notes", "example", SessionKind::Local);
        let mut play = Play::new();
        let mut app = App::new();
        play.retry = Some(Endpoint::Unix(game.path.clone()));
        play.on_event(&mut app, Event::Connected);
        (play, app, game)
    }

    fn timeout() -> RpcError {
        let mut e = RpcError::new(agent_proto::code::UNAVAILABLE, "no answer in 10s; the game is busy");
        e.data = Some(json!({"timeout": true}));
        e
    }

    fn lines(play: &Play, app: &App) -> Vec<String> {
        play.link_view(app).notes.iter().map(|n| n.line.clone()).collect()
    }

    #[test]
    fn missing_calls_are_one_quiet_line_with_no_method_names() {
        let (mut play, mut app, _game) = paired();
        let all: Vec<&str> = FEATURES
            .iter()
            .map(|(m, _)| *m)
            .filter(|m| !LIVE_EDITS.contains(m))
            .collect();
        play.received_methods(&mut app, Ok(json!(all)));
        let view = play.link_view(&app);
        // The agent API keeps the raw reasons.
        assert!(view.unavailable.iter().any(|r| r.contains(sim::method::OBJECT_SET)));
        let missing: Vec<_> = view
            .notes
            .iter()
            .filter(|n| n.kind == notes::NoteKind::Missing)
            .collect();
        assert_eq!(missing.len(), 1, "{:?}", view.notes);
        assert_eq!(missing[0].line, notes::missing_line(true));
        for note in view.notes.iter() {
            for text in std::iter::once(&note.line).chain(&note.tip) {
                assert!(!notes::names_a_method(text), "{text}");
            }
        }

        // Several kinds of missing call still make one line.
        play.received_methods(&mut app, Ok(json!([])));
        let view = play.link_view(&app);
        let missing = view.notes.iter().filter(|n| n.kind == notes::NoteKind::Missing).count();
        assert_eq!(missing, 1);
        assert!(!view.can_sample);
        for note in view.notes.iter() {
            for text in std::iter::once(&note.line).chain(&note.tip) {
                assert!(!notes::names_a_method(text), "{text}");
            }
        }
    }

    #[test]
    fn repeated_timeouts_are_one_line_with_retry() {
        let (mut play, mut app, _game) = paired();
        play.received_methods(&mut app, Ok(json!(FEATURES.iter().map(|(m, _)| *m).collect::<Vec<_>>())));
        for _ in 0..3 {
            play.presence_answer(&mut app, Purpose::Indicator, Err(timeout()));
            play.presence_answer(&mut app, Purpose::Marks, Err(timeout()));
        }
        let timeouts: Vec<_> = lines(&play, &app)
            .into_iter()
            .filter(|l| l == notes::TIMEOUT_LINE)
            .collect();
        assert_eq!(timeouts.len(), 1);
        assert_eq!(lines(&play, &app), [notes::TIMEOUT_LINE]);
        for line in lines(&play, &app) {
            assert!(!notes::names_a_method(&line) && !line.contains("10s") && !line.contains("code"));
        }
        // The raw reason stays for the agent API.
        assert!(play.link_view(&app).unavailable.iter().any(|r| r.contains("no answer in")));
        // Retry forgets it until the next answer says otherwise.
        play.retry_presence();
        assert!(lines(&play, &app).is_empty());
    }
}
