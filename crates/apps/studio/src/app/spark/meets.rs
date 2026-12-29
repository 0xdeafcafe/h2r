//! Where Guilty Spark's answers come from (docs/apps/studio/spark.md, "The
//! first time"): the guide or an AI, how the three AIs stand, which page of
//! his box that is, and what a press on one of them does. The pages are
//! `spark_guide::meet`, the programs `assistant::connect`.

use std::io;

use spark_guide::lines::{self, How, Lost};
use spark_guide::meet::{self, Meets, Mind, Scene, Source, Stands};

use super::super::App;
use super::{Spark, Talk, index};
use crate::assistant::connect::{self, Links, Standing};
use crate::assistant::conversation::{Choice, Way};
use crate::assistant::ollama::Pull;

/// What was asked in a picture of the guide's answer, and of its having none.
const ASKED: [&str; 2] = ["how do i make my snipr fire rokets", "what is the meaning of the ring"];
/// What [`App::spark_poses`] takes.
const STATES: &str = "first, ready, choose, get, sign-in, asleep, model, download, connected, results, nothing or lost";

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
        match self.scene {
            Scene::First => lines::INTRODUCTION.to_owned(),
            Scene::Choose => lines::WHOSE.to_owned(),
            Scene::Waits(mind) => lines::waits(mind),
            Scene::SignIn(mind) => lines::sign_in(mind),
            Scene::Wakes(mind) => lines::wakes(mind),
            Scene::NeedsModel(mind) => lines::needs_model(mind),
            Scene::Connected => lines::connected(self.ready().map_or("", |(who, _)| who)),
        }
    }

    /// The AI that can answer already, and how.
    pub(crate) fn ready(&self) -> Option<(&'static str, How)> {
        self.by.map(|(choice, how)| (choice.label(), how))
    }
}

/// Who answers a question now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Minds {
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
    /// His box asks where his answers are to come from, or `chooses` one of
    /// the three AIs at once.
    pub(super) fn meets(&mut self, chooses: bool) {
        index::ready();
        let scene = if chooses { Scene::Choose } else { Scene::First };
        self.meeting = Meeting { how: Meets { chooses, ..Meets::default() }, scene, ..Meeting::default() };
        self.talk = Some(Talk::Meets);
    }

    /// Nothing was pressed in it yet: it goes when the person goes on working.
    pub(super) fn meets_idly(&self) -> bool {
        self.talk == Some(Talk::Meets) && self.meeting.how == Meets::default()
    }

    /// **Choose one** and **Use another AI**: the three there are.
    pub(crate) fn meets_all(&mut self) {
        self.meeting.how = Meets { chooses: true, ..Meets::default() };
        self.meeting.wrong.clear();
    }

    /// **Back**: from one of the three to all of them, and from there to
    /// where they were opened: the question that was asked, or the first page.
    pub(crate) fn meets_back(&mut self) {
        self.meeting.wrong.clear();
        if self.meeting.how.picked.take().is_some() {
            self.meeting.how.chooses = true;
        } else if self.asked.looked {
            self.talk = Some(Talk::Ask);
        } else {
            self.meeting.how = Meets::default();
        }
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
        self.spark_minds() != Minds::Looking
    }

    /// Who answers a question now: the one new conversations are with, else
    /// the first of the three that can. One the person chose is not gone
    /// round: while it cannot answer nobody does.
    pub(super) fn spark_minds(&mut self) -> Minds {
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
                return Minds::By(choice, how);
            }
            if standing == Standing::Looking {
                return Minds::Looking;
            }
        }
        Minds::Nobody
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
        let now = Mind::ALL.map(|mind| stands(&self.assistant_standing(choice(mind))));
        let was = self.spark.meeting.by;
        let by = match picked.map(choice) {
            Some(picked) => how(&self.assistant_standing(picked)).map(|how| (picked, how)).or(was.filter(|(c, _)| *c == picked)),
            None => match self.spark_minds() {
                Minds::By(choice, how) => Some((choice, how)),
                Minds::Looking => was,
                Minds::Nobody => was.filter(|_| self.spark.meeting.how.taken),
            },
        };
        let m = &mut self.spark.meeting;
        (m.stands, m.by) = (meet::follow(m.stands, now), by);
        let scene = meet::scene(&m.how, m.stands);
        if std::mem::replace(&mut m.scene, scene) == scene {
            return;
        }
        m.wrong.clear();
        // The button that had the keyboard is gone.
        m.focus |= m.focused;
        if let (Scene::Connected, Some(mind)) = (scene, picked) {
            self.spark_has(choice(mind));
        }
    }

    /// His answers come from `choice` from now on, as the person said.
    fn spark_has(&mut self, choice: Choice) {
        self.assistant_prefers(choice);
        self.spark_answers_from(Source::Ai);
    }

    /// Where his answers come from, from now on.
    pub(crate) fn spark_answers_from(&mut self, source: Source) {
        if let Err(why) = self.spark.choose(|c| c.answers = source) {
            self.error(format!("The setting was not kept: {why}"));
        }
    }

    /// **Use the guide**: no AI, and what was asked is looked up there.
    pub(crate) fn spark_uses_guide(&mut self) {
        self.spark_answers_from(Source::Guide);
        let question = self.spark.asked.about.clone();
        if question.is_empty() {
            self.spark.listen();
        } else {
            self.spark_ask(&question);
        }
    }

    /// **Use Codex**, for the one that can answer already.
    pub(crate) fn spark_uses_ready(&mut self) {
        let Some((choice, _)) = self.spark.meeting.by else { return };
        self.spark.meeting.how.taken = true;
        self.spark_has(choice);
        self.spark_meets();
    }

    /// The three AIs, for somebody who has met him.
    pub(crate) fn spark_chooses_ai(&mut self) {
        self.spark.meets(true);
        self.spark_meets();
    }

    /// An AI is to answer: the one there is, else he asks which. Until one
    /// can, the guide goes on answering.
    pub(crate) fn spark_wants_ai(&mut self) {
        if self.spark_minds() == Minds::Nobody {
            self.spark.hush();
            self.spark_chooses_ai();
        } else {
            self.spark_answers_from(Source::Ai);
        }
    }

    /// The AI that answers for him now, if one can.
    pub(crate) fn spark_answers_by(&mut self) -> Option<&'static str> {
        match self.spark_minds() {
            Minds::By(choice, _) => Some(choice.label()),
            _ => None,
        }
    }

    /// The AI the person chose, and why it cannot answer now.
    pub(super) fn spark_lost(&mut self) -> (&'static str, Lost) {
        self.assistant_open();
        let Some(choice) = self.assistant.settings().chosen() else { return ("", Lost::Nobody) };
        let lost = if self.assistant_standing(choice) == Standing::SignedOut { Lost::SignedOut } else { Lost::Gone };
        (choice.label(), lost)
    }

    /// **Sign in**, where the one they chose is signed out: its page, and its
    /// own sign-in with it.
    pub(crate) fn spark_signs_in(&mut self) {
        let chosen = self.assistant.settings().chosen();
        self.spark_chooses_ai();
        if let Some(mind) = Mind::ALL.into_iter().find(|mind| Some(choice(*mind)) == chosen) {
            self.spark_takes(mind);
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
            Some(Mind::Ollama) if matches!(state, "sign-in" | "lost") => return Err("Ollama has no account to sign in to".to_owned()),
            Some(who) => who,
            None if ollama => Mind::Ollama,
            None => Mind::Codex,
        };
        let ready = Standing::Ready(if mind == Mind::Ollama { connect::HERE } else { connect::SIGNED_IN });
        let (standing, picked) = match state {
            "first" | "choose" | "results" | "nothing" => (Standing::Missing, false),
            "ready" => (ready, false),
            "lost" => (Standing::SignedOut, false),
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
        if matches!(state, "results" | "nothing" | "lost") {
            self.spark_asks_of(ASKED[usize::from(state == "nothing")]);
            self.spark_looks_up((state == "lost").then(|| (mind.name(), Lost::SignedOut)));
            return Ok(());
        }
        self.spark.meets(state == "choose");
        let m = &mut self.spark.meeting;
        m.how.picked = picked.then_some(mind);
        if state == "connected" {
            // As if they had pressed it before: a picture is no choice of anybody's.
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

    const QUESTION: &str = "what is the meaning of the ring";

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
    fn an_ai_is_got_ready_and_chosen_once_it_can_answer() {
        let (mut app, _dir) = app();
        let (fake, codex) = gets_codex(&mut app);
        app.spark_introduces().unwrap();
        assert_eq!((app.spark.meeting.scene, app.spark.words().0.as_str()), (Scene::First, lines::INTRODUCTION));
        app.spark.meets_all();
        until(&mut app, |app| app.spark.meeting.scene == Scene::Choose && app.spark.meeting.stands[0] == Stands::Missing);

        assert_eq!(app.spark_takes(Mind::Codex), Some(connect::install_url(choice(Mind::Codex))));
        assert_eq!(app.spark.meeting.scene, Scene::Waits(Mind::Codex));
        codex.lock().unwrap().there = true;
        app.assistant.links.look_again();
        until(&mut app, |app| app.spark.meeting.scene == Scene::SignIn(Mind::Codex));
        assert_eq!(app.assistant.links.awaited, Some(choice(Mind::Codex)), "it is looked for no sooner than any other");
        assert_eq!(app.spark_takes(Mind::Codex), None, "the sign-in is its own");
        assert_eq!(app.spark.meeting.wrong, "");
        assert!(app.assistant.settings().chosen().is_none() && app.spark.choices().answers == Source::Guide, "it is chosen before it can answer");
        codex.lock().unwrap().signed_in = true;
        app.assistant.links.look_again();
        until(&mut app, |app| app.spark.meeting.scene == Scene::Connected);
        assert_eq!((app.assistant.settings().chosen(), app.spark.choices().answers), (Some(choice(Mind::Codex)), Source::Ai));
        frame(&mut app, "settings");
        assert!(fake.sent().is_empty(), "something was asked by itself");
        // And it answers.
        app.spark_ask(QUESTION);
        until(&mut app, |app| app.spark.asked.waits.is_some());
        assert_eq!(app.assistant.get(app.spark.chat.as_ref().unwrap()).unwrap().choice, choice(Mind::Codex));
        // Its page is gone with the next frame, and so is the wait.
        frame(&mut app, "settings");
        assert_eq!(app.assistant.links.awaited, None);
    }

    #[test]
    fn one_that_can_answer_already_is_offered_and_not_taken() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[(choice(Mind::Ollama), Standing::Ready(connect::HERE))]);
        frame(&mut app, "settings");
        app.spark_introduces().unwrap();
        assert_eq!((app.spark.meeting.scene, app.spark.meeting.ready()), (Scene::First, Some(("Ollama", How::Here))));
        frame(&mut app, "settings");
        assert!(app.assistant.settings().chosen().is_none() && app.spark.choices().answers == Source::Guide, "he chose it");
        app.spark_uses_ready();
        assert_eq!(app.spark.meeting.scene, Scene::Connected);
        assert_eq!(app.spark.words().0, lines::connected("Ollama"));
        assert_eq!((app.assistant.settings().chosen(), app.spark.choices().answers), (Some(choice(Mind::Ollama)), Source::Ai));
    }

    #[test]
    fn the_guide_is_used_from_any_page_and_asks_nobody() {
        let (mut app, _dir) = app();
        let ready = Standing::Ready(connect::SIGNED_IN);
        app.assistant.links = Links::posed(&[(choice(Mind::Codex), ready)]);
        app.spark_introduces().unwrap();
        app.spark_uses_guide();
        assert_eq!((app.spark.talk.clone(), app.spark.choices().answers), (Some(Talk::Ask), Source::Guide));
        app.spark_ask("make a hill");
        assert!(app.spark.chat.is_none() && !app.spark.asked.found.is_empty());
        // While one is waited for, too.
        app.spark.meets(true);
        app.spark_takes(Mind::Claude);
        app.spark_uses_guide();
        frame(&mut app, "settings");
        assert_eq!((app.spark.talk.clone(), app.assistant.links.awaited), (Some(Talk::Ask), None));
        assert_eq!(app.spark.asked.found[0].title, "Make a hill", "what was asked is gone");
    }

    #[test]
    fn back_goes_up_one_page_and_to_the_question() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[]);
        app.spark_introduces().unwrap();
        app.spark.meets_all();
        app.spark_takes(Mind::Claude);
        frame(&mut app, "settings");
        assert_eq!(app.spark.meeting.scene, Scene::Waits(Mind::Claude));
        for wants in [Scene::Choose, Scene::First] {
            app.spark.meets_back();
            frame(&mut app, "settings");
            assert_eq!(app.spark.meeting.scene, wants);
        }
        assert_eq!(app.assistant.links.awaited, None);
        // Opened for a question, it goes back to that.
        app.spark_ask(QUESTION);
        assert_eq!(app.spark.asked.answer, lines::NOTHING);
        app.spark_asks_instead();
        assert_eq!((app.spark.meeting.scene, app.spark.asked.typed.as_str()), (Scene::Choose, QUESTION));
        app.spark.meets_back();
        assert_eq!((app.spark.talk.clone(), app.spark.asked.answer.as_str()), (Some(Talk::Ask), lines::NOTHING));
    }

    #[test]
    fn one_question_goes_to_the_ai_they_chose_and_the_next_to_the_guide() {
        let (mut app, _dir) = app();
        let fake = Fakes::install(&mut app);
        // One that is only signed in was never chosen.
        app.spark_ask(QUESTION);
        app.spark_asks_instead();
        assert_eq!(app.spark.meeting.scene, Scene::Choose);
        app.assistant_prefers(choice(Mind::Claude));
        app.spark.meets_back();
        app.spark_asks_instead();
        until(&mut app, |_| !fake.sent().is_empty());
        assert_eq!((app.spark.talk.clone(), app.spark.choices().answers), (Some(Talk::Ask), Source::Guide));
        app.spark_ask("make a hill");
        assert!(app.spark.asked.looked && app.spark.asked.waits.is_none());
    }

    #[test]
    fn the_ai_they_chose_is_not_gone_round_and_the_guide_answers_for_it() {
        let (mut app, _dir) = app();
        let rush = Choice::ALL[2];
        let ready = || Standing::Ready(connect::SIGNED_IN);
        app.assistant_prefers(rush);
        app.assistant.links = Links::posed(&[(rush, ready()), (choice(Mind::Codex), ready())]);
        app.spark_introduces().unwrap();
        assert_eq!(app.spark.meeting.ready(), Some((rush.label(), How::SignedIn)));
        app.spark_uses_ready();
        assert_eq!((app.spark.meeting.scene, app.assistant.settings().choice), (Scene::Connected, rush));
        // It cannot answer now, and another could: he says so.
        app.assistant.links = Links::posed(&[(rush, Standing::SignedOut), (choice(Mind::Codex), ready())]);
        app.spark_ask("make a hill");
        assert_eq!(app.spark.words().0, lines::without(rush.label(), Lost::SignedOut, true));
        assert_eq!((app.spark.asked.found[0].title.as_str(), app.spark.chat.clone()), ("Make a hill", None), "it went to one they did not choose");
        // Nor is it changed by getting another that is not there yet.
        app.spark.meets(true);
        app.spark_takes(Mind::Claude);
        assert_eq!((app.assistant.settings().choice, app.spark.choices().answers), (rush, Source::Ai));
    }

    #[test]
    fn an_ai_is_wanted_in_settings_and_is_chosen_where_there_is_none() {
        let (mut app, _dir) = app();
        app.assistant.links = Links::posed(&[]);
        app.spark_wants_ai();
        assert_eq!((app.spark.meeting.scene, app.spark.choices().answers), (Scene::Choose, Source::Guide));
        app.spark.hush();
        app.assistant.links = Links::posed(&[(choice(Mind::Claude), Standing::Ready(connect::SIGNED_IN))]);
        app.spark_wants_ai();
        assert_eq!((app.spark.talk.clone(), app.spark.choices().answers), (None, Source::Ai));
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
        app.spark.meets_all();
        app.spark_takes(Mind::Claude);
        frame(&mut app, "settings");
        assert_eq!(app.spark.meeting.scene, Scene::Waits(Mind::Claude));
        // Put away, nothing is looked for any more.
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
