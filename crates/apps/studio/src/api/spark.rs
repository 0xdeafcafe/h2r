//! `spark.*`: Guilty Spark, ick's helper (docs/apps/studio/spark.md, "The API").
//! `spark.look` is what is on screen, by id; `spark.show` shines on one of
//! those ids and no other. Nothing here presses anything.

use serde_json::{Value, json};
use spark_guide::meet::{Mind, Source};
use spark_guide::pace::Speaks;
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::guide::index;

pub struct SparkApi;

pub(super) const LOOK: &str = "spark.look";
pub(super) const SHOW: &str = "spark.show";
pub(super) const SAY: &str = "spark.say";
pub(super) const STATE: &str = "spark.state";
pub(super) const STOP: &str = "spark.stop";
pub(super) const SET: &str = "spark.set";
pub(super) const FIND: &str = "spark.find";
pub(super) const INTRODUCE: &str = "spark.introduce";

const NOW: &str = r#"{"here":"boolean","out":"boolean","place":"[number,number]|null","speaks":"on|faults|off","says":"string","asking":"boolean","meeting":"first|choose|get|sign-in|asleep|model|connected|null","answers":"guide|ai","found":"[{title,says,does,to}]","thinking":"boolean","step":"integer|null","of":"integer|null","control":"string|null","done":"boolean","page":"string","hints_seen":"integer","hums":"integer"}"#;

const METHODS: &[MethodDef] = &[
    def(
        LOOK,
        "The controls on screen now, as the last frame drew them: their ids for `spark.show`, names, what they do, the pane they are in, why one is off, and whether it is scrolled out of sight. `find` keeps those with its words. Never what a picture or a sound holds",
        r#"{"find?":"string"}"#,
        r#"{"page":"string","controls":"[{id,name,does,in,off?,hidden?}]"}"#,
        "{}",
    ),
    def(
        SHOW,
        "Guilty Spark shines on `control`, an id `spark.look` gives (or a name only one control has), and says `words`. `step` and `of` number it in a walk. `done_when` is press (the default), typed, change, page:ID or shown:CONTROL: `spark.state` says `done` once the person did it. REFUSED, with the nearest ids, when nothing on screen has that id",
        r#"{"control":"string","words":"string","step?":"integer","of?":"integer","done_when?":"string"}"#,
        r#"{"control":"string"}"#,
        r#"{"control":"spark-example/example","words":"Press this one."}"#,
    ),
    def(SAY, "Guilty Spark says `words`, at most 170 letters, with nothing to point at. `**` round a word makes it bold", r#"{"words":"string"}"#, NOW, r#"{"words":"The level is saved."}"#),
    def(STATE, "What Guilty Spark says and points at now, and whether the last `spark.show` was done. `out` is whether the last frame had him out of his place in the status bar. `meeting` is the page of his box while it is about where his answers come from, `answers` is where they do, and `found` is the list the guide gave to the last question, as in `spark.find`. `hums` counts the times he made his sound, and `chat` is the conversation an AI answers his last question in", "{}", NOW, "{}"),
    def(STOP, "Guilty Spark puts his box and his light away, and any walk ends", "{}", NOW, "{}"),
    def(
        SET,
        "How much Guilty Spark speaks, as in Settings and the menu of his place in the status bar: `on` is hints and errors, `faults` only when something is wrong, and `off` puts him away and keeps him quiet. `answers` is where the answers to his questions come from: `guide` searches the guide, and `ai` asks the one the person has connected, and is REFUSED while none can answer. `place` is where he hovers, as a drag of him sets it: how far across and down the window, each 0 to 1, or `corner` for the corner of the page. All are the person's own choice and are kept",
        r#"{"speaks?":"on|faults|off","answers?":"guide|ai","place?":"[number,number]|corner"}"#,
        NOW,
        r#"{"speaks":"faults"}"#,
    ),
    def(
        FIND,
        "What Guilty Spark finds in the guide for `question`, with no AI: the best five at most, by plain words in any order, other forms of a word and a letter or two wrong. Each is a title, the sentence that matched, and what he does with it: `walk` leads through it, and `guide` opens the page in `to`, at its heading. Changes nothing on screen",
        r#"{"question":"string"}"#,
        r#"{"found":"[{title,says,does,to}]"}"#,
        r#"{"question":"how do I make it rain"}"#,
    ),

    def(
        INTRODUCE,
        "Guilty Spark says who he is and asks where his answers are to come from, the guide or an AI, as he does by himself the first time ever. It then counts as said. With `state` his box is as it would be then, for a picture of it: `first` (no AI is there), `ready` (one is signed in), `choose` (the three AIs), `get` (one is being installed), `sign-in`, `asleep`, `model` and `download` (the last three are Ollama's), `connected`, `results` (the guide's answer to a question), `nothing` (it has none) or `lost` (the AI is signed out, and the guide answers). `who` is the AI it is about, Codex if you do not say. Stand-ins take the programs' places until `spark.stop`, so a state is REFUSED in a person's own window: start ick with no window for it",
        r#"{"state?":"first|ready|choose|get|sign-in|asleep|model|download|connected|results|nothing|lost","who?":"codex|claude|ollama"}"#,

        NOW,
        "{}",
    ),
];

impl Provider for SparkApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            LOOK => look(app, &p),
            SHOW => show(app, &p),
            SAY => say(app, &p),
            STATE => Ok(app.spark_state()),
            STOP => {
                app.spark.hush();
                app.spark_unposes();
                Ok(app.spark_state())
            }
            SET => set(app, &p),
            FIND => find(&p),
            INTRODUCE => introduce(app, &p),
            _ => return None,
        })
    }
}

fn not_kept(why: std::io::Error) -> agent_proto::RpcError {
    err(code::FAILED, format!("The setting was not kept: {why}"))
}

fn set(app: &mut App, p: &P) -> Reply {
    let speaks = p.opt_str("speaks")?.map(|s| serde_json::from_value::<Speaks>(json!(s)).map_err(|_| err(code::INVALID_PARAMS, "speaks: on, faults or off"))).transpose()?;
    let answers = p.opt_str("answers")?.map(|s| serde_json::from_value::<Source>(json!(s)).map_err(|_| err(code::INVALID_PARAMS, "answers: guide or ai"))).transpose()?;
    let place = p.get("place").map(place).transpose()?;
    if speaks.is_none() && answers.is_none() && place.is_none() {
        return Err(err(code::INVALID_PARAMS, "speaks (on, faults or off), answers (guide or ai) or place ([across, down] or corner) is missing"));
    }
    if answers == Some(Source::Ai) && app.spark_answers_by().is_none() {
        return Err(err(code::REFUSED, "No AI can answer now: the person connects one in Settings, Connections, or in his box (spark.introduce)"));
    }
    if let Some(speaks) = speaks {
        app.spark.speaks(speaks).map_err(not_kept)?;
    }
    if let Some(answers) = answers {
        app.spark.choose(|c| c.answers = answers).map_err(not_kept)?;
    }
    if let Some(place) = place {
        app.spark.choose(|c| c.place = place).map_err(not_kept)?;
    }
    Ok(app.spark_state())
}

/// Where he is to hover, None for his corner.
fn place(v: &Value) -> Result<Option<[f32; 2]>, agent_proto::RpcError> {
    if v == "corner" {
        return Ok(None);
    }
    let at: Option<[f32; 2]> = serde_json::from_value(v.clone()).ok();
    at.filter(|at| at.iter().all(|n| (0.0..=1.0).contains(n))).map(Some)
        .ok_or_else(|| err(code::INVALID_PARAMS, "place: [across, down], each 0 to 1, or corner"))
}

fn find(p: &P) -> Reply {
    let found: Vec<Value> = index::answers(p.str("question")?).iter().map(crate::app::spark::found).collect();
    Ok(json!({"found": found}))
}

fn introduce(app: &mut App, p: &P) -> Reply {
    let who = p.opt_str("who")?.map(|who| Mind::of(who).ok_or_else(|| err(code::INVALID_PARAMS, "who: codex, claude or ollama"))).transpose()?;
    match p.opt_str("state")? {
        None if who.is_some() => return Err(err(code::INVALID_PARAMS, "who goes with a state")),
        None => app.spark_introduces().map_err(not_kept)?,
        Some(_) if !app.no_window => return Err(err(code::REFUSED, "This is a person's own window, and a state would stand in for their programs: start ick with no window for a picture")),
        Some(state) => app.spark_poses(state, who).map_err(|why| err(code::INVALID_PARAMS, why))?,
    }
    Ok(app.spark_state())
}

fn look(app: &App, p: &P) -> Reply {
    let find = p.opt_str("find")?.unwrap_or_default().to_lowercase();
    let has = |c: &&spark_guide::look::Control| {
        let all = format!("{} {} {}", c.id, c.name, c.does).to_lowercase();
        find.split_whitespace().all(|word| all.contains(word))
    };
    let controls: Vec<Value> = app.spark.screen.iter().filter(has).map(|c| serde_json::to_value(c).expect("a control")).collect();
    Ok(json!({"page": app.spark.page, "controls": controls}))
}

fn words<'a>(p: &'a P) -> Result<&'a str, agent_proto::RpcError> {
    let words = p.str("words")?.trim();
    let long = spark_guide::plain(words).chars().count();
    if words.is_empty() {
        return Err(err(code::INVALID_PARAMS, "words is empty"));
    }
    if long > spark_guide::LONGEST {
        return Err(err(code::INVALID_PARAMS, format!("words is {long} letters: his box holds {}", spark_guide::LONGEST)));
    }
    Ok(words)
}

fn show(app: &mut App, p: &P) -> Reply {
    let whole = |name: &str| p.get(name).and_then(Value::as_u64).map(|n| n as usize);
    let place = match (whole("step"), whole("of")) {
        (Some(step), Some(of)) if (1..=of).contains(&step) => Some([step, of]),
        (None, None) => None,
        _ => return Err(err(code::INVALID_PARAMS, "step and of go together, and step is from 1 to of")),
    };
    let done = p.opt_str("done_when")?.or(Some("press"));
    app.spark_show(p.str("control")?, words(p)?, place, done).map_err(|(why, near)| {
        let near = if near.is_empty() { "spark.look lists what is".to_owned() } else { format!("the nearest are {}", near.join(", ")) };
        err(code::REFUSED, format!("{why}: {near}"))
    })
}

fn say(app: &mut App, p: &P) -> Reply {
    let words = words(p)?.to_owned();
    app.spark.drops();
    app.spark.says(words);
    Ok(app.spark_state())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spark_guide::look::Control;

    #[test]
    fn an_id_nothing_has_is_refused_with_the_nearest() {
        let mut app = App::default();
        app.spark.screen = vec![Control { id: "strip/ground".into(), name: "Ground".into(), rect: [0.0, 0.0, 9.0, 9.0], ..Control::default() }];
        let mut ask = |method: &str, params: Value| SparkApi.call(&mut app, method, &params).expect("a method of his");
        let why = ask(SHOW, json!({"control": "strip/grond", "words": "This one."})).unwrap_err();
        assert!(why.message.contains("strip/ground"), "{}", why.message);
        assert_eq!(ask(SHOW, json!({"control": "strip/ground", "words": "This one."})).unwrap()["control"], "strip/ground");
        assert_eq!(ask(STATE, json!({})).unwrap()["control"], "strip/ground");
        assert_eq!(ask(STOP, json!({})).unwrap()["control"], Value::Null);
        assert!(ask(SAY, json!({"words": "x".repeat(171)})).is_err());
    }

    #[test]
    fn how_much_he_speaks_is_set_and_he_says_who_he_is_when_asked() {
        let mut app = App::default();
        let mut ask = |method: &str, params: Value| SparkApi.call(&mut app, method, &params).expect("a method of his");
        let now = ask(SET, json!({"speaks": "off"})).unwrap();
        assert_eq!((&now["speaks"], &now["here"]), (&json!("off"), &json!(false)));
        assert!(ask(SET, json!({"speaks": "never"})).unwrap_err().message.contains("faults"));
        assert!(ask(SET, json!({})).is_err() && ask(SET, json!({"answers": "me"})).unwrap_err().message.contains("guide"));
        assert_eq!(ask(SET, json!({"answers": "guide"})).unwrap()["answers"], "guide");
        assert_eq!(ask(SET, json!({"place": [0.25, 0.5]})).unwrap()["place"], json!([0.25, 0.5]));
        for wrong in [json!([0.5]), json!([0.5, 1.5]), json!("left")] {
            assert!(ask(SET, json!({"place": wrong})).unwrap_err().message.contains("corner"));
        }
        assert_eq!(ask(SET, json!({"place": "corner"})).unwrap()["place"], Value::Null);
        let now = ask(INTRODUCE, json!({})).unwrap();
        assert_eq!(now["says"], spark_guide::lines::INTRODUCTION);
        assert_eq!((&now["speaks"], &now["here"]), (&json!("off"), &json!(true)), "he comes out to say it");
        assert_eq!(ask(STOP, json!({})).unwrap()["here"], false);
    }

    #[test]
    fn the_guide_is_searched_and_nothing_on_screen_changes() {
        let mut app = App::default();
        let mut ask = |question: &str| SparkApi.call(&mut app, FIND, &json!({"question": question})).expect("a method of his").unwrap();
        let found = ask("how do i make my snipr fire rokets");
        assert_eq!((&found["found"][0]["does"], &found["found"][0]["to"]), (&json!("walk"), &json!("fire")));
        assert_eq!(ask("flurble gazork")["found"], json!([]));
        assert!(app.spark.talk.is_none());
    }

    #[test]
    fn each_page_of_his_box_can_be_opened_for_a_picture_and_none_in_a_persons_window() {
        let mut app = App::default();
        let pose = |app: &mut App, params: Value| SparkApi.call(app, INTRODUCE, &params).expect("a method of his");
        assert_eq!(pose(&mut app, json!({"state": "first"})).unwrap_err().code, code::REFUSED);
        app.no_window = true;
        for (state, meeting, says) in [
            ("first", json!("first"), "come from?"),
            ("ready", json!("first"), "come from?"),
            ("choose", json!("choose"), "Whose?"),
            ("get", json!("get"), "Install Codex"),
            ("sign-in", json!("sign-in"), "Now sign in"),
            ("asleep", json!("asleep"), "Now open Ollama"),
            ("model", json!("model"), "every byte"),
            ("download", json!("model"), "every byte"),
            ("connected", json!("connected"), "Codex answers for me now"),
            ("results", Value::Null, ""),
            ("nothing", Value::Null, "has nothing on that"),
            ("lost", Value::Null, "Codex is signed out"),
        ] {
            let now = pose(&mut app, json!({"state": state})).unwrap();
            assert_eq!(now["meeting"], meeting, "{state}");
            assert!(now["says"].as_str().unwrap().contains(says), "{state}: {}", now["says"]);
            assert_eq!(app.spark_pull().is_some(), state == "download", "{state}");
            let found = now["found"].as_array().unwrap();
            assert_eq!(!found.is_empty(), matches!(state, "results" | "lost"), "{state}");
        }
        assert!(app.assistant.settings().chosen().is_none() && app.spark.choices().answers == Source::Guide, "a picture chose somebody");
        let now = pose(&mut app, json!({"state": "sign-in", "who": "claude"})).unwrap();
        assert!(now["says"].as_str().unwrap().contains("Claude"));
        for wrong in [json!({"state": "gone"}), json!({"state": "model", "who": "codex"}), json!({"state": "sign-in", "who": "ollama"}), json!({"state": "lost", "who": "ollama"}), json!({"who": "claude"})] {
            assert_eq!(pose(&mut app, wrong).unwrap_err().code, code::INVALID_PARAMS);
        }
        let now = SparkApi.call(&mut app, STOP, &json!({})).unwrap().unwrap();
        assert_eq!(now["meeting"], Value::Null);
        assert!(!app.assistant_standing(crate::assistant::conversation::Choice::ALL[0]).ready(), "the stand-ins stayed");
    }
}
