//! His box while it is about whose mind he borrows
//! (docs/apps/studio/spark.md, "The first time"). Which page that is, is
//! `app::spark::Meeting`'s to say.

use dear_imgui_rs::Ui;
use spark_guide::lines;
use spark_guide::meet::{self, Mind, Scene, Stands};
use spark_guide::pace::Speaks;

use super::{ask_field, ask_off, kept, marked};
use crate::app::App;
use crate::assistant::ollama;
use crate::ui::kit::bar;
use crate::ui::kit::button::{self, Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::layout::{self, Column};
use crate::ui::kit::offer::{Comes, Offer, offers};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::{focus, keys, prose};

fn id(mind: Mind) -> &'static str {
    match mind {
        Mind::Codex => "spark-codex",
        Mind::Claude => "spark-claude",
        Mind::Ollama => "spark-ollama",
    }
}

/// What the button beside `mind` does.
fn does(mind: Mind, how: Stands) -> &'static str {
    match (how, mind) {
        (Stands::Looking | Stands::Missing, Mind::Codex) => "Opens OpenAI's page for it in your browser",
        (Stands::Looking | Stands::Missing, Mind::Claude) => "Opens Anthropic's page for it in your browser",
        (Stands::Looking | Stands::Missing, Mind::Ollama) => "Opens Ollama's page for it in your browser",
        (Stands::SignedOut, _) => "Opens its own sign-in, in a terminal. ick sees no password and no key",
        (Stands::Asleep | Stands::NoModel, _) => "Shows what it still needs",
        (Stands::Ready, _) => "He answers through it from now on",
    }
}

pub(super) fn draw(ui: &Ui, app: &mut App, column: &mut Column<'_>) {
    let scene = app.spark.meeting.scene;
    if std::mem::take(&mut app.spark.meeting.focus) {
        match scene {
            Scene::Kept | Scene::Connected => app.spark.typing = true,
            _ => focus::next(ui),
        }
    }
    if scene == Scene::Kept {
        column.put(|w| ask_field(ui, app, w));
    }
    let (words, _) = app.spark.words();
    column.put(|w| prose::say(ui, t::TEXT, &marked(&words), w));
    match scene {
        Scene::First | Scene::Kept => column.put(|w| all_three(ui, app, w)),
        Scene::Waits(mind) | Scene::SignIn(mind) | Scene::Wakes(mind) => column.put(|w| the_one(ui, app, mind, scene, w)),
        Scene::NeedsModel(mind) => column.put(|w| model(ui, app, mind, w)),
        Scene::Connected => {
            column.put(|w| questions(ui, app, w));
            column.put(|w| ask_field(ui, app, w));
        }
        Scene::Alone | Scene::Through => {}
    }
    let failed = app.spark_pull().and_then(|pull| pull.failed.clone()).filter(|_| matches!(scene, Scene::NeedsModel(_)));
    let wrong = failed.unwrap_or_else(|| app.spark.meeting.wrong.clone());
    if !wrong.is_empty() {
        column.put(|w| feedback::explain(ui, Level::Error, &wrong, w));
    }
    column.put(|_| foot(ui, app, scene));
    app.spark.meeting.focused = ui.is_window_focused() && (keys::steering() || ui.io().want_text_input());
}

fn takes(ui: &Ui, app: &mut App, mind: Mind) {
    if let Some(url) = app.spark_takes(mind) {
        button::open_web(ui, url);
    }
}

/// Codex, Claude and Ollama, each with what comes next for it.
fn all_three(ui: &Ui, app: &mut App, width: f32) {
    let stands = app.spark.meeting.stands;
    let first = meet::first(stands);
    let rows = Mind::ALL.map(|mind| {
        let how = stands[mind as usize];
        let button = Button::new(id(mind), lines::offers(mind, how), does(mind, how))
            .tone(if mind == first { Tone::Primary } else { Tone::Plain })
            .off((how == Stands::Looking).then_some("He is still looking for it"));
        Offer { name: mind.name(), said: lines::stands(mind, how), ink: t::DIM, comes: None, button: Some(button) }
    });
    if let Some(n) = offers(ui, &rows, width) {
        takes(ui, app, Mind::ALL[n]);
    }
}

/// The one they are getting ready, and what it needs from them.
fn the_one(ui: &Ui, app: &mut App, mind: Mind, scene: Scene, width: f32) {
    let row = |said, comes, button| Offer { name: mind.name(), said, ink: t::WARN, comes, button };
    let row = match scene {
        Scene::SignIn(_) => {
            let how = Stands::SignedOut;
            row(lines::stands(mind, how), None, Some(Button::new(id(mind), lines::offers(mind, how), does(mind, how)).tone(Tone::Primary)))
        }
        Scene::Wakes(_) => row(lines::stands(mind, Stands::Asleep), Some(Comes::Sometime), None),
        _ => {
            let again = Button::new(id(mind), "Open the page again", does(mind, Stands::Missing));
            row(lines::NOT_YET, Some(Comes::Sometime), Some(again))
        }
    };
    if row.comes.is_some() && (app.no_window || app.notices.is_front()) {
        crate::perf::keep_slow();
    }
    if offers(ui, &[row], width).is_some() {
        takes(ui, app, mind);
    }
}

/// The model Ollama can download, how large it is, and how far that is.
fn model(ui: &Ui, app: &mut App, mind: Mind, width: f32) {
    let (name, bytes) = App::assistant_offer();
    let comes = app.spark_pull().filter(|pull| pull.failed.is_none());
    let (said, share, button) = match comes {
        Some(pull) => (
            format!("{}, {} of {}", pull.model, ollama::size(pull.at[0]), ollama::size(pull.at[1])),
            Some(Comes::Part(pull.share())),
            Button::new("spark-model-stop", "Stop", "Ends the download. What is here already is not downloaded again"),
        ),
        None => (
            format!("{name}, {}", ollama::size(bytes)),
            None,
            Button::new("spark-model", "Download", "Ollama downloads this model to your computer and keeps it").tone(Tone::Primary),
        ),
    };
    let on = comes.is_none();
    let row = Offer { name: mind.name(), said: &said, ink: t::DIM, comes: share, button: Some(button) };
    if offers(ui, &[row], width).is_some() {
        app.spark_downloads(on);
    }
}

/// Three to try. A press asks at once.
fn questions(ui: &Ui, app: &mut App, width: f32) {
    let ids = ["spark-try-0", "spark-try-1", "spark-try-2"];
    layout::column_wide(ui, width, |column| {
        for (id, question) in ids.into_iter().zip(lines::QUESTIONS) {
            if column.put(|_| Button::new(id, question, "Asks him this").tone(Tone::Link).show(ui)) {
                app.spark_ask(question);
            }
        }
    });
}

fn foot(ui: &Ui, app: &mut App, scene: Scene) {
    let skip = Button::new("spark-skip-him", "Skip him", "Puts him in his place in the corner, and he keeps quiet until you press it");
    let not_now = |does| Button::new("spark-not-now", "Not now", does).key(Bound::Own("Esc"));
    bar::action_group_spaced(ui, space::WORD, |row| match scene {
        Scene::Alone => {
            if row.show(Button::new("spark-stay", "Let him stay", lines::SPEAKS[0].2).tone(Tone::Primary).key(Bound::Own("Esc"))) {
                app.spark.hush();
            }
            if row.show(skip) {
                kept(app, |spark| spark.speaks(Speaks::Off));
            }
        }
        Scene::First => {
            if row.show(not_now("Puts his box away. He asks again when he cannot answer you alone")) {
                app.spark.hush();
            }
            if row.show(skip) {
                kept(app, |spark| spark.speaks(Speaks::Off));
            }
        }
        Scene::Through => {
            if row.show(Button::new("spark-ask-him", "Ask something", "Opens his box, for a question").tone(Tone::Primary)) {
                app.spark.listen();
            }
            if row.show(skip) {
                kept(app, |spark| spark.speaks(Speaks::Off));
            }
            if row.show(Button::new("spark-another", "Use another", "Codex, Claude or Ollama").tone(Tone::Link)) {
                app.spark.meets_all();
            }
        }
        Scene::Waits(_) | Scene::SignIn(_) | Scene::Wakes(_) | Scene::NeedsModel(_) => {
            if row.show(Button::new("spark-another", "Pick another", "Codex, Claude or Ollama")) {
                app.spark.meets_all();
            }
            let does = match app.spark_pull() {
                Some(pull) if pull.failed.is_none() => "Puts his box away. The download goes on",
                _ => "Puts his box away. He asks again when he cannot answer you alone",
            };
            if row.show(not_now(does)) {
                app.spark.hush();
            }
        }
        Scene::Connected => {
            if row.show(Button::new("spark-go", "Ask", "He answers, and shows you").tone(Tone::Primary).off(ask_off(app))) {
                let question = app.spark.asked.typed.clone();
                app.spark_ask(&question);
            }
            if row.show(Button::new("spark-fine", "Very well", "Puts this away").key(Bound::Own("Esc"))) {
                app.spark.hush();
            }
        }
        Scene::Kept => {
            if row.show(not_now("Puts his box and the question away")) {
                app.spark.hush();
            }
            if let Some(page) = app.spark.asked.page
                && row.show(Button::new("spark-guide", "Open the guide", "The guide's page about it").tone(Tone::Link))
                && let Err(why) = app.open_guide(page)
            {
                app.error(why);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::spark::Talk;
    use crate::headless::Headless;
    use crate::script::{Button as Mouse, Step};
    use crate::ui::kit::touch::roll;
    use dear_imgui_rs::{Condition, Key};

    fn posed(state: &str) -> App {
        let mut app = App::default();
        app.no_window = true;
        app.spark_poses(state, None).unwrap();
        app
    }

    /// A frame of his box alone: what Tab can go to in it, in order, and
    /// which of them the keyboard is on.
    fn frame(h: &mut Headless, app: &mut App) -> (Vec<(u32, String)>, u32) {
        let mut on = 0;
        roll::start();
        h.draw(|ui| {
            crate::ui::kit::begin_frame(ui);
            ui.window("His box###meets-test").position([0.0; 2], Condition::Always).size([320.0, 420.0], Condition::Always).build(|| {
                roll::page();
                layout::column_wide(ui, super::super::BOX, |column| {
                    column.gap(space::WORD);
                    draw(ui, app, column);
                });
            });
            crate::ui::kit::end_frame(ui);
            on = roll::focused();
        })
        .unwrap();
        (roll::take(), on)
    }

    #[test]
    fn tab_goes_down_his_box_in_the_order_it_is_read() {
        for (state, order) in [
            ("first", &["Get Codex", "Get Claude", "Get Ollama", "Not now", "Skip him"][..]),
            ("ready", &["Ask something", "Skip him", "Use another"][..]),
            ("get", &["Open the page again", "Pick another", "Not now"][..]),
            ("sign-in", &["Sign in", "Pick another", "Not now"][..]),
            ("asleep", &["Pick another", "Not now"][..]),
            ("model", &["Download", "Pick another", "Not now"][..]),
            ("question", &["Ask Guilty Spark", "Get Codex", "Get Claude", "Get Ollama", "Not now", "Open the guide"][..]),
        ] {
            let mut h = Headless::blind([640.0, 480.0]).unwrap();
            let mut app = posed(state);
            frame(&mut h, &mut app);
            app.spark.call();
            for _ in 0..3 {
                frame(&mut h, &mut app);
            }
            for (n, name) in order.iter().enumerate() {
                let (all, on) = frame(&mut h, &mut app);
                assert_eq!(all.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(), order, "{state}");
                let at = all.iter().find(|(id, _)| *id == on).map(|(_, name)| name.as_str());
                assert_eq!(at, Some(*name), "{state}, after {n} presses of Tab");
                h.hold(Key::Tab, true);
                frame(&mut h, &mut app);
                h.hold(Key::Tab, false);
                frame(&mut h, &mut app);
            }
        }
    }

    #[test]
    fn a_question_to_try_is_asked_at_once_and_escape_puts_any_page_away() {
        let mut h = Headless::blind([1440.0, 900.0]).unwrap();
        let mut app = posed("connected");
        h.frames(&mut app, 4).unwrap();
        h.step(&mut app, &Step::Click("###spark-try-1".into(), Mouse::Left)).unwrap();
        assert_ne!(app.spark.talk, Some(Talk::Meets));
        assert!(app.spark.chat.is_some(), "it was not asked");
        for state in ["first", "ready", "get", "sign-in", "asleep", "model", "download", "connected", "question"] {
            app.spark_poses(state, None).unwrap();
            h.frames(&mut app, 3).unwrap();
            assert_eq!(app.spark.talk, Some(Talk::Meets), "{state}");
            h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
            assert_eq!(app.spark.talk, None, "{state}");
        }
    }

    #[test]
    fn not_now_and_pick_another_do_what_they_say() {
        let mut h = Headless::blind([1440.0, 900.0]).unwrap();
        let mut app = posed("sign-in");
        h.frames(&mut app, 4).unwrap();
        h.step(&mut app, &Step::Click("###spark-another".into(), Mouse::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(app.spark.meeting.scene, Scene::First);
        h.step(&mut app, &Step::Click("###spark-not-now".into(), Mouse::Left)).unwrap();
        assert!(app.spark.talk.is_none());
    }
}
