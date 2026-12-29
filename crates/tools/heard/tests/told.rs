//! The attribute on an invented
//! editor.

use heard_macro::heard;

/// Cannot be written in words.
struct Picture;

#[derive(Debug)]
enum Step {
    Move { by: f32 },
}

#[derive(Default)]
struct App {
    at: f32,
}

#[heard(looks(shown))]
impl App {
    /// It draws the picture anew if that is old, and changes nothing.
    pub fn shown(&mut self) -> f32 {
        self.nudge(0.0);
        self.at
    }
    pub fn go(&mut self, step: Step, times: u32) -> Result<(), String> {
        let Step::Move { by } = step;
        for _ in 0..times {
            self.nudge(by);
        }
        Ok(())
    }
    pub fn nudge(&mut self, by: f32) {
        self.at += by;
    }
    pub fn paint(&mut self, _with: &Picture, (x, _y): (f32, f32), mut name: String, act: impl FnOnce() -> f32) {
        name.push('!');
        self.at = x + act();
    }
    pub fn any<T>(&mut self, of: &T) -> usize {
        std::mem::size_of_val(of)
    }
    pub fn dispatch(&mut self, step: Step) {
        if heard::takes(&step) {
            return;
        }
        let _ = self.go(step, 1);
    }
}

fn lines(sent: &[heard::Sent]) -> Vec<String> {
    sent.iter().map(ToString::to_string).collect()
}

/// Would fail if a call were lost, told twice, told with another's values, or
/// if a method another called were taken for the hand's.
#[test]
fn a_call_is_told_once_with_its_values_and_what_it_calls_is_not() {
    let mut app = App::default();
    app.nudge(9.0);
    heard::listen();
    app.go(Step::Move { by: 1.5 }, 2).unwrap();
    app.nudge(0.25);
    let sent = heard::stop();
    assert_eq!(lines(&sent), ["go: step=Move { by: 1.5 }, times=2", "nudge: by=0.25"]);
    assert_eq!(app.at, 12.25, "the calls were carried out");
    app.nudge(1.0);
    assert!(heard::stop().is_empty(), "nobody listens");
}

/// Would fail if a look at what is there were told, or what it calls.
#[test]
fn a_look_is_not_told_and_nor_is_what_it_calls() {
    let mut app = App::default();
    heard::listen();
    assert_eq!(app.shown(), 0.0);
    app.nudge(1.0);
    assert_eq!(lines(&heard::stop()), ["nudge: by=1.0"]);
    assert_eq!(app.shown(), 1.0);
}

/// Would fail if a page of the web that a method asks for were lost behind it.
#[test]
fn what_is_asked_of_the_outside_is_told_even_from_within() {
    heard::listen();
    {
        let _go = heard::enter("go", String::new);
        heard::outside("open https://example.com");
    }
    assert_eq!(lines(&heard::stop()), ["go", "outside: open https://example.com"]);
    heard::outside("nobody listens");
    assert!(heard::stop().is_empty());
}

#[test]
fn what_has_no_words_is_a_question_mark() {
    let mut app = App::default();
    heard::listen();
    app.paint(&Picture, (1.0, 2.0), "sky".into(), || 3.0);
    app.any(&4_u8);
    assert_eq!(lines(&heard::stop()), ["paint: with=?, name=\"sky\", act=?", "any: of=?"]);
    assert_eq!(app.at, 4.0);
}

/// Would fail if a test that listens let an action go through.
#[test]
fn an_action_is_told_and_not_carried_out() {
    let mut app = App::default();
    heard::listen();
    app.dispatch(Step::Move { by: 5.0 });
    assert_eq!(lines(&heard::stop()), ["action Move { by: 5.0 }"]);
    assert_eq!(app.at, 0.0);
    app.dispatch(Step::Move { by: 5.0 });
    assert_eq!(app.at, 5.0);
}
