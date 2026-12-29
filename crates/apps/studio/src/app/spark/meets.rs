//! Whose mind Guilty Spark borrows (docs/apps/studio/spark.md, "The first
//! time"): how the three stand, which page of his box that is, and what a
//! press on one of them does. The pages are `spark_guide::meet`, the
//! programs `assistant::connect`.

use std::io;

use spark_guide::lines::{self, How};
use spark_guide::meet::{self, Meets, Mind, Scene, Stands};

use super::super::App;
use super::{Asked, Spark, Talk};
use crate::assistant::connect::{self, Links, Standing};
use crate::assistant::conversation::{Choice, Way};
use crate::assistant::ollama::Pull;

/// The question his box shows for a picture of a kept one.
const KEPT: &str = "How do I make my sniper fire a rocket?";
/// What [`App::spark_poses`] takes.
const STATES: &str = "first, ready, get, sign-in, asleep, model, download, connected or question";

/// Where he and the person are in it.
#[derive(Default)]
pub(crate) struct Meeting {
    pub how: Meets,
    pub scene: Scene,
    pub stands: [Stands; 3],
    /// Who answers for him, and how.
    by: Option<(Choice, How)>,
    /// Why the last press did nothing.
    pub wrong: String,
    /// The keyboard goes into his box when it is next drawn.
    pub focus: bool,
    /// The last frame had it there.
    pub focused: bool,
}

impl Meeting {
    pub(super) fn words(&self) -> String {
        let name = || self.by.map_or("", |(choice, _)| choice.label());
        match self.scene {
            Scene::Alone => lines::ALONE.to_owned(),
            Scene::First => lines::INTRODUCTION.to_owned(),
            Scene::Through => lines::through(name(), self.by.map_or(How::SignedIn, |(_, how)| how)),
            Scene::Waits(mind) => lines::waits(mind),
            Scene::SignIn(mind) => lines::sign_in(mind),
            Scene::Wakes(mind) => lines::wakes(mind),
            Scene::NeedsModel(mind) => lines::needs_model(mind),
            Scene::Connected => lines::connected(name()),
            Scene::Kept => lines::KEPT.to_owned(),
        }
    }
}

/// Who answers a question now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Answers {
    Looking,
    Nobody,
    By(Choice, How),
}

/// The connection that is `mind`.
fn choice(mind: Mind) -> Choice {
    let way = match mind {
        Mind::Codex => Way::Codex,
        Mind::Claude => Way::Claude,
        Mind::Ollama => Way::Ollama,
    };
    Choice::ALL.into_iter().find(|c| c.way == way).expect("each is a way")
}

fn stands(standing: &Standing) -> Stands {
    match standing {
        Standing::Looking => Stands::Looking,
        Standing::Missing => Stands::Missing,
        Standing::SignedOut => Stands::SignedOut,
        Standing::Asleep => Stands::Asleep,
        Standing::NoModel => Stands::NoModel,
        Standing::Ready(_) => Stands::Ready,
    }
}

fn how(standing: &Standing) -> Option<How> {
    match standing {
        Standing::Ready(connect::KEYED) => Some(How::Keyed),
        Standing::Ready(connect::HERE) => Some(How::Here),
        Standing::Ready(_) => Some(How::SignedIn),
        _ => None,
    }
}

impl Spark {
    /// His box asks whose mind he borrows. `kept` is whether a question
    /// waits for the answer.
    pub(super) fn meets(&mut self, kept: bool) {
        let scene = if kept { Scene::Kept } else { Scene::First };
        self.meeting = Meeting { how: Meets { kept, ..Meets::default() }, scene, ..Meeting::default() };
        self.talk = Some(Talk::Meets);
    }

    /// Nothing was pressed in it yet and no question waits: it goes when the
    /// person goes on working.
    pub(super) fn meets_idly(&self) -> bool {
        self.talk == Some(Talk::Meets) && self.meeting.how == Meets::default()
    }

    /// **Use another** and **Pick another**: all three again.
    pub(crate) fn meets_all(&mut self) {
        (self.meeting.how.picked, self.meeting.how.all) = (None, true);
        self.meeting.wrong.clear();
    }
}

impl App {
    /// He says who he is, which counts from now on, whatever is pressed.
    pub(crate) fn spark_introduces(&mut self) -> io::Result<()> {
        self.spark_unposes();
        let kept = self.spark.introduces();
        self.spark_meets();
        kept
    }

    /// Whether it is known who can answer for him, so that he need not
    /// change his words while he says who he is.
    pub(crate) fn spark_knows_minds(&mut self) -> bool {
        !self.spark.choices().asks || self.spark_minds() != Answers::Looking
    }

    /// Who answers a question now: the one new conversations are with, else
    /// the first of the three that can. One the person chose is not gone
    /// round: while it cannot answer nobody does.
    pub(super) fn spark_minds(&mut self) -> Answers {
        self.assistant_open();
        let settings = self.assistant.settings();
        let mut all = vec![settings.choice];
        if settings.chosen().is_none() {
            all.extend(Mind::ALL.map(choice).into_iter().filter(|c| *c != settings.choice));
        }
        // All of them are looked up at once.
        let all: Vec<_> = all.into_iter().map(|c| (c, self.assistant_standing(c))).collect();
        for (choice, standing) in all {
            if let Some(how) = how(&standing) {
                return Answers::By(choice, how);
            }
            if standing == Standing::Looking {
                return Answers::Looking;
            }
        }
        Answers::Nobody
    }

    /// Follows how the three stand while his box is about them, and goes on
    /// by itself once one can answer.
    pub(super) fn spark_meets(&mut self) {
        let meets = self.spark.talk == Some(Talk::Meets);
        let picked = self.spark.meeting.how.picked.filter(|_| meets);
        self.assistant.links.awaited = picked.map(choice);
        if !meets {
            return;
        }
        if !self.spark.choices().asks {
            // His answers use nobody: he offers nobody.
            match self.spark.meets_idly() {
                true => self.spark.meeting.scene = Scene::Alone,
                false => self.spark.hush(),
            }
            return;
        }
        let now = Mind::ALL.map(|mind| stands(&self.assistant_standing(choice(mind))));
        let was = self.spark.meeting.by;
        let by = match picked.map(choice) {
            Some(picked) => how(&self.assistant_standing(picked)).map(|how| (picked, how)).or(was.filter(|(c, _)| *c == picked)),
            None => match self.spark_minds() {
                Answers::By(choice, how) => Some((choice, how)),
                Answers::Looking => was,
                Answers::Nobody => None,
            },
        };
        let m = &mut self.spark.meeting;
        (m.stands, m.by) = (meet::follow(m.stands, now), by);
        let scene = meet::scene(&m.how, by.is_some(), m.stands);
        if std::mem::replace(&mut m.scene, scene) == scene {
            return;
        }
        m.wrong.clear();
        // The button that had the keyboard is gone.
        m.focus |= m.focused;
        if scene != Scene::Connected {
            return;
        }
        if let Some(mind) = picked {
            self.assistant_prefers(choice(mind));
        }
        let question = self.spark.asked.typed.trim().to_owned();
        if self.spark.meeting.how.kept && !question.is_empty() {
            self.spark_ask(&question);
        }
    }

    /// The button of `mind` was pressed: it is the one to get ready. The
    /// page to open for that, where there is one.
    pub(crate) fn spark_takes(&mut self, mind: Mind) -> Option<&'static str> {
        let m = &mut self.spark.meeting;
        m.how.picked = Some(mind);
        m.wrong.clear();
        let stands = m.stands[mind as usize];
        self.spark_meets();
        match stands {
            Stands::Missing => return Some(connect::install_url(choice(mind))),
            Stands::SignedOut => {
                if let Err(why) = self.assistant_sign_in(choice(mind)) {
                    self.spark.meeting.wrong = why;
                }
            }
            Stands::Looking | Stands::Asleep | Stands::NoModel | Stands::Ready => {}
        }
        None
    }

    /// Has Ollama download its model, or ends that.
    pub(crate) fn spark_downloads(&mut self, on: bool) {
        self.spark.meeting.wrong.clear();
        if !on {
            self.assistant.links.pull = None;
        } else if let Err(why) = self.assistant_download() {
            self.spark.meeting.wrong = why;
        }
    }

    /// The model Ollama downloads now.
    pub(crate) fn spark_pull(&self) -> Option<&Pull> {
        self.assistant.links.pull.as_ref()
    }

    /// His box as it is in `state`, with stand-ins for the programs, for a
    /// picture of it. Until [`Self::spark_unposes`] nothing real is asked or
    /// started.
    pub(crate) fn spark_poses(&mut self, state: &str, who: Option<Mind>) -> Result<(), String> {
        let ollama = matches!(state, "asleep" | "model" | "download");
        let mind = match who {
            Some(Mind::Codex | Mind::Claude) if ollama => return Err(format!("{state} is a state of Ollama alone")),
            Some(Mind::Ollama) if state == "sign-in" => return Err("Ollama has no account to sign in to".to_owned()),
            Some(who) => who,
            None if ollama => Mind::Ollama,
            None => Mind::Codex,
        };
        let ready = Standing::Ready(if mind == Mind::Ollama { connect::HERE } else { connect::SIGNED_IN });
        let (standing, picked) = match state {
            "first" | "question" => (Standing::Missing, false),
            "ready" => (ready, false),
            "get" => (Standing::Missing, true),
            "sign-in" => (Standing::SignedOut, true),
            "asleep" => (Standing::Asleep, true),
            "model" | "download" => (Standing::NoModel, true),
            "connected" => (ready, true),
            _ => return Err(format!("state: {STATES}")),
        };
        self.spark_unposes();
        self.assistant_open();
        let posed = Links::posed(&[(choice(mind), standing)]);
        self.spark.real = Some(std::mem::replace(&mut self.assistant.links, posed));
        self.spark.hush();
        let kept = state == "question";
        self.spark.meets(kept);
        if kept {
            self.spark.asked = Asked { typed: KEPT.to_owned(), page: Some("level"), ..Asked::default() };
        }
        let m = &mut self.spark.meeting;
        m.how.picked = picked.then_some(mind);
        if state == "connected" {
            // As if he had said so before: a picture is no choice of anybody's.
            m.scene = Scene::Connected;
        }
        if state == "download" {
            self.spark_downloads(true);
        }
        self.spark_meets();
        Ok(())
    }

    /// The real programs again, after [`Self::spark_poses`].
    pub(crate) fn spark_unposes(&mut self) {
        if let Some(links) = self.spark.real.take() {
            self.assistant.links = links;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::assistant::connect::Machine;
    use crate::assistant::tests::Fakes;
    use spark_guide::pace::Busy;

    const QUESTION: &str = "why is the moon round";

    fn app() -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().to_owned());
        (app, dir)
    }

    /// A frame on `page`, in which nothing is pressed.
    fn frame(app: &mut App, page: &'static str) {
        app.poll_assistant();
        app.spark_saw(crate::ui::kit::pointed::Screen { controls: Vec::new(), pressed: None, typed: None }, page, Busy::default());
    }

    fn until(app: &mut App, there: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !there(app) {
            assert!(Instant::now() < end, "it never came: {:?}", app.spark.meeting.scene);
            std::thread::sleep(Duration::from_millis(5));
            frame(app, "settings");
        }
    }

    /// This computer as somebody gets Codex: installed, and signed in.
    #[derive(Default)]
    struct Codex {
        there: bool,
        signed_in: bool,
    }

    /// Fake programs, of which Codex alone is or is not there. The rest of
    /// what they do is [`Fakes`]'.
    fn gets_codex(app: &mut App) -> (Fakes, Arc<Mutex<Codex>>) {
        let fake = Fakes::install(app);
        let codex = Arc::<Mutex<Codex>>::default();
        let (found, asked) = (codex.clone(), codex.clone());
        let machine = app.assistant.links.machine.clone();
        app.assistant.links = Links::with(Machine {
            find: Arc::new(move |name| (name == "codex" && found.lock().unwrap().there).then(|| PathBuf::from("/apps/codex"))),
            run: Arc::new(move |_| Ok((asked.lock().unwrap().signed_in, "Logged in using ChatGPT".to_owned()))),
            ..machine
        });
        (fake, codex)
    }

    #[test]
    fn a_question_is_kept_while_one_is_got_ready_and_asked_once_it_is() {
        let (mut app, _dir) = app();
        let (_fake, codex) = gets_codex(&mut app);
        app.spark_ask(QUESTION);
        until(&mut app, |app| app.spark.meeting.scene == Scene::Kept);
        assert_eq!((app.spark.asked.typed.as_str(), app.spark.asked.page), (QUESTION, Some("level")));
        // Going on with something else does not lose it.
        frame(&mut app, "world");
        assert_eq!(app.spark.talk, Some(Talk::Meets));

        assert_eq!(app.spark_takes(Mind::Codex), Some(connect::install_url(choice(Mind::Codex))));
        assert_eq!(app.spark.meeting.scene, Scene::Waits(Mind::Codex));
        assert!(app.assistant.settings().chosen().is_none(), "it is chosen before it can answer");
        codex.lock().unwrap().there = true;
        app.assistant.links.look_again();
        until(&mut app, |app| app.spark.meeting.scene == Scene::SignIn(Mind::Codex));
        assert_eq!(app.assistant.links.awaited, Some(choice(Mind::Codex)), "it is looked for no sooner than any other");
        assert_eq!(app.spark_takes(Mind::Codex), None, "the sign-in is its own");
        assert_eq!(app.spark.meeting.wrong, "");
        codex.lock().unwrap().signed_in = true;
        app.assistant.links.look_again();
        until(&mut app, |app| app.spark.asked.waits.is_some());
        assert_eq!(app.spark.talk, Some(Talk::Ask));
        let chat = app.assistant.get(app.spark.chat.as_ref().unwrap()).unwrap();
        assert_eq!(chat.choice, choice(Mind::Codex));
        assert_eq!(app.assistant.settings().chosen(), Some(choice(Mind::Codex)));
        frame(&mut app, "settings");
        assert_eq!(app.assistant.links.awaited, None);
    }

    #[test]
    fn whoever_can_answer_already_does_and_is_nobodys_choice() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[(choice(Mind::Ollama), Standing::Ready(connect::HERE))]);
        app.spark_introduces().unwrap();
        assert_eq!(app.spark.meeting.scene, Scene::Through);
        assert_eq!(app.spark.words().0, lines::through("Ollama", How::Here));
        assert!(app.assistant.settings().chosen().is_none());
        // All three again, though one can answer.
        app.spark.meets_all();
        frame(&mut app, "settings");
        assert_eq!(app.spark.meeting.scene, Scene::First);
        assert_eq!(app.spark_takes(Mind::Ollama), None);
        assert_eq!(app.spark.meeting.scene, Scene::Connected);
        assert_eq!(app.assistant.settings().chosen(), Some(choice(Mind::Ollama)));
    }

    #[test]
    fn a_choice_that_was_made_stays_and_is_not_gone_round() {
        let (mut app, _dir) = app();
        let rush = Choice::ALL[2];
        let ready = || Standing::Ready(connect::SIGNED_IN);
        app.assistant_prefers(rush);
        app.assistant.links = Links::posed(&[(rush, ready()), (choice(Mind::Codex), ready())]);
        app.spark_introduces().unwrap();
        assert_eq!(app.spark.words().0, lines::through(rush.label(), How::SignedIn));
        assert_eq!(app.assistant.settings().choice, rush);
        // It cannot answer now, and another could: he asks.
        app.spark.hush();
        app.assistant.links = Links::posed(&[(choice(Mind::Codex), ready())]);
        app.spark_ask(QUESTION);
        assert_eq!(app.spark.meeting.scene, Scene::Kept);
        assert_eq!((app.assistant.settings().choice, app.spark.chat.clone()), (rush, None), "it went to one they did not choose");
        // Nor is it changed by getting another that is not there yet.
        app.spark_takes(Mind::Claude);
        assert_eq!(app.assistant.settings().choice, rush);
    }

    #[test]
    fn with_his_answers_to_use_nobody_he_offers_nobody() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[]);
        app.spark.choose(|c| c.asks = false).unwrap();
        app.spark_introduces().unwrap();
        assert_eq!((app.spark.meeting.scene, app.spark.words().0.as_str()), (Scene::Alone, lines::ALONE));
        app.spark_ask(QUESTION);
        assert_eq!((app.spark.talk.clone(), app.spark.words().0.as_str()), (Some(Talk::Ask), lines::NOT_FOUND));
        // Turned off while a question was kept.
        app.spark.choose(|c| c.asks = true).unwrap();
        app.spark_ask(QUESTION);
        assert_eq!(app.spark.meeting.scene, Scene::Kept);
        app.spark.choose(|c| c.asks = false).unwrap();
        frame(&mut app, "settings");
        assert_eq!(app.spark.talk, None);
    }

    #[test]
    fn who_goes_on_working_has_met_him_and_who_waits_has_not() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[]);
        frame(&mut app, "settings");
        app.spark_introduces().unwrap();
        frame(&mut app, "world");
        assert_eq!(app.spark.talk, None);
        app.spark_introduces().unwrap();
        app.spark_takes(Mind::Claude);
        frame(&mut app, "settings");
        assert_eq!(app.spark.meeting.scene, Scene::Waits(Mind::Claude));
        // Not now, and nothing is looked for any more.
        app.spark.hush();
        frame(&mut app, "settings");
        assert_eq!((app.spark.talk.clone(), app.assistant.links.awaited), (None, None));
        assert!(app.spark.choices().introduced);
    }

    #[test]
    fn his_key_goes_into_the_box_and_then_puts_it_away() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[]);
        app.spark_introduces().unwrap();
        app.spark.call();
        assert!(app.spark.meeting.focus && app.spark.talk == Some(Talk::Meets));
        app.spark.meeting.focused = true;
        app.spark.call();
        assert_eq!(app.spark.talk, None);
    }

    #[test]
    fn ollama_downloads_its_model_and_can_be_stopped() {
        let (mut app, _dir) = app();
        app.spark_poses("model", None).unwrap();
        app.spark_downloads(true);
        until(&mut app, |app| app.spark_pull().is_some_and(|pull| pull.at[0] > 0));
        assert!(app.spark_pull().unwrap().share() < 1.0);
        assert_eq!(app.spark.meeting.scene, Scene::NeedsModel(Mind::Ollama));
        app.spark_downloads(false);
        assert!(app.spark_pull().is_none());
    }
}
