//! `spark.*`: Guilty Spark, ick's helper (docs/apps/studio/spark.md, "The API").
//! `spark.look` is what is on screen, by id; `spark.show` shines on one of
//! those ids and no other. Nothing here presses anything.

use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub struct SparkApi;

pub(super) const LOOK: &str = "spark.look";
pub(super) const SHOW: &str = "spark.show";
pub(super) const SAY: &str = "spark.say";
pub(super) const STATE: &str = "spark.state";
pub(super) const STOP: &str = "spark.stop";

const NOW: &str = r#"{"here":"boolean","says":"string","asking":"boolean","thinking":"boolean","step":"integer|null","of":"integer|null","control":"string|null","done":"boolean","page":"string","hints_seen":"integer","hums":"integer"}"#;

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
    def(STATE, "What Guilty Spark says and points at now, and whether the last `spark.show` was done. `hums` counts the times he made his sound, and `chat` is the conversation an assistant answers his last question in", "{}", NOW, "{}"),
    def(STOP, "Guilty Spark puts his box and his light away, and any walk ends", "{}", NOW, "{}"),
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
                Ok(app.spark_state())
            }
            _ => return None,
        })
    }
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
}
