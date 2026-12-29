//! `rules.steps` and `rules.step`: a handler of the open game type script as
//! steps, and a change to one of them (docs/apps/studio/design/game-types.md,
//! "Events"). It reads and writes through [`rules_steps`], as the page does.

use rules_steps::{Block, NewKind, Piece, Slot, SlotKind, Step};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::text_byte;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::rules_edit::{self, RulesEditor};

#[derive(Default)]
pub struct GameTypeSteps;

const STEPS: &str = r#"{"name":"string (on kill, or a function's name)","handlers":"[{name,line}] (all that have steps)","steps":"[{step,verb,says,depth,line,places:[{place,text,kind:name|number|time|words|tag|code,asks?}]}]","gaps":"integer (places of the script with nothing picked)"}"#;

/// What a step to add is called.
const KINDS: [(&str, NewKind); 6] = [
    ("score", NewKind::Score),
    ("hud", NewKind::Hud),
    ("call", NewKind::Call),
    ("set", NewKind::Set),
    ("if", NewKind::If),
    ("players", NewKind::Players),
];

const METHODS: &[MethodDef] = &[
    MethodDef {
        name: m::RULES_STEPS,
        summary: "The handler or the function at a place of the open game type script (without one, at the cursor) as steps: what starts it, and each thing it does with the places that can be picked. REFUSED where there is none",
        params: r#"{"line?":"integer","col?":"integer"}"#,
        result: STEPS,
        example: r#"{"line":8,"col":5}"#,
        planned: None,
    },
    MethodDef {
        name: m::RULES_STEP,
        summary: "Change the steps rules.steps answers, as one step of the script's Undo: do set puts value in a place of a step, add puts a new one (kind) after a step or first inside it (inside), remove takes one out with all it holds. Answers the steps as they are after",
        params: r#"{"do":"set|add|remove","step":"integer","place?":"integer","value?":"string","kind?":"score|hud|call|set|if|players","inside?":"boolean","line?":"integer","col?":"integer"}"#,
        result: STEPS,
        example: r#"{"do":"add","step":1,"kind":"score","line":8,"col":5}"#,
        planned: None,
    },
];

impl Provider for GameTypeSteps {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        METHODS.iter().any(|d| d.name == method).then(|| call(&mut app.rules, method, &P(params)))
    }
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn call(r: &mut RulesEditor, method: &str, p: &P) -> Reply {
    let byte = if p.get("line").is_some() || p.get("col").is_some() { text_byte(&r.text, p)? } else { r.cursor };
    let block = rules_steps::read(&r.text, byte).map_err(refused)?;
    if method == m::RULES_STEPS {
        return Ok(answer(&r.text, &block));
    }
    let n = p.usize("step")?;
    let step = block.steps.get(n).ok_or_else(|| {
        err(code::INVALID_PARAMS, format!("step: {} has {}, from 0", block.head.name, block.steps.len()))
    })?;
    let edit = match p.str("do")? {
        "set" => {
            let at = p.usize("place")?;
            let slot = step.slots().nth(at).ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("place: step {n} has {}, from 0", step.slots().count()))
            })?;
            rules_steps::put(slot, p.str("value")?)
        }
        "add" => {
            let kind = p.str("kind")?;
            let Some((_, new)) = KINDS.iter().find(|(name, _)| *name == kind) else {
                return Err(err(code::INVALID_PARAMS, format!("kind: {kind:?} is none of {}", KINDS.map(|(name, _)| name).join(", "))));
            };
            block.add(&r.text, n, p.bool("inside")?, *new)
        }
        "remove" => block.remove(&r.text, n).ok_or_else(|| refused("What starts it cannot be taken out"))?,
        other => return Err(err(code::INVALID_PARAMS, format!("do: {other:?} is none of set, add, remove"))),
    };
    let text = edit.apply(&r.text);
    // The handler starts where it did, whatever changed in it.
    let start = block.head.range.start;
    let next = rules_steps::read(&text, start).map_err(|why| refused(format!("Not changed: {why}")))?;
    if text != r.text {
        r.step_write(rules_edit::Edit::to(text, edit.range.start));
    }
    Ok(answer(&r.text, &next))
}

fn answer(text: &str, block: &Block) -> Value {
    let line = |byte: usize| rules_edit::position_at(text, byte).line + 1;
    let step = |(n, s): (usize, &Step)| {
        json!({
            "step": n,
            "verb": s.verb.title(),
            "says": says(s),
            "depth": s.depth,
            "line": line(s.range.start),
            "places": s.slots().enumerate().map(place).collect::<Vec<_>>(),
        })
    };
    json!({
        "name": block.head.name,
        "handlers": rules_steps::heads(text).iter().map(|h| json!({"name": h.name, "line": line(h.range.start)})).collect::<Vec<_>>(),
        "steps": block.steps.iter().enumerate().map(step).collect::<Vec<_>>(),
        "gaps": rules_steps::gaps(text).len(),
    })
}

fn place((n, slot): (usize, &Slot)) -> Value {
    let kind = match slot.kind {
        SlotKind::Name => "name",
        SlotKind::Number => "number",
        SlotKind::Time => "time",
        SlotKind::Words => "words",
        SlotKind::Tag => "tag",
        SlotKind::Code => "code",
    };
    let mut out = json!({"place": n, "text": slot.text, "kind": kind});
    if let Some(asks) = slot.asks {
        out["asks"] = asks.into();
    }
    out
}

/// The step as it reads on its card.
fn says(step: &Step) -> String {
    let words = step.pieces.iter().filter_map(|p| match p {
        Piece::Words(words) => Some(words.as_str()),
        Piece::Slot(slot) => Some(slot.asks.unwrap_or(&slot.text)),
        Piece::Break => None,
    });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "rules \"T\" 1\ntype slayer\n\non kill(victim, killer) {\n    score(killer, 1)\n    if killer != none {\n        end_round()\n    }\n}\n";

    fn opened() -> RulesEditor {
        let mut r = RulesEditor::default();
        r.set_text(SRC.to_owned());
        r
    }

    fn ask(r: &mut RulesEditor, method: &str, params: Value) -> Reply {
        call(r, method, &P(&params))
    }

    #[test]
    fn a_handler_reads_as_steps_with_their_places() {
        let mut r = opened();
        let v = ask(&mut r, m::RULES_STEPS, json!({"line": 5, "col": 6})).unwrap();
        assert_eq!((v["name"].as_str(), v["handlers"][0]["line"].as_u64()), (Some("on kill"), Some(4)));
        let verbs: Vec<_> = v["steps"].as_array().unwrap().iter().map(|s| s["verb"].as_str().unwrap()).collect();
        assert_eq!(verbs, ["When", "Do", "If", "Do"], "{v}");
        assert_eq!((v["steps"][3]["depth"].as_u64(), v["steps"][3]["line"].as_u64()), (Some(2), Some(7)));
        assert!(v["steps"][1]["places"].as_array().unwrap().iter().any(|p| p["text"] == "killer" && p["kind"] == "name"));
        let e = ask(&mut r, m::RULES_STEPS, json!({"line": 1, "col": 1})).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
    }

    #[test]
    fn a_step_is_added_filled_and_taken_out_each_one_step_of_undo() {
        let mut r = opened();
        let at = |more: Value| {
            let mut v = json!({"line": 4, "col": 4});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v
        };
        let v = ask(&mut r, m::RULES_STEP, at(json!({"do": "add", "step": 1, "kind": "score"}))).unwrap();
        assert_eq!((v["gaps"].as_u64(), v["steps"].as_array().unwrap().len()), (Some(1), 5), "{v}");
        let gap = v["steps"][2]["places"].as_array().unwrap().iter().position(|p| p["asks"].is_string()).unwrap();
        let v = ask(&mut r, m::RULES_STEP, at(json!({"do": "set", "step": 2, "place": gap, "value": "killer"}))).unwrap();
        assert_eq!(v["gaps"], 0);
        assert_eq!(r.text.matches("score(killer, 1)").count(), 2, "{}", r.text);
        ask(&mut r, m::RULES_STEP, at(json!({"do": "remove", "step": 2}))).unwrap();
        assert_eq!(r.text, SRC);
        let filled = |r: &RulesEditor| r.text.matches("score(killer, 1)").count();
        assert!(r.form_step(true) && filled(&r) == 2, "{}", r.text);
        assert!(r.form_step(true) && filled(&r) == 1 && r.text != SRC, "{}", r.text);
        assert!(r.form_step(true) && r.text == SRC, "{}", r.text);
        assert!(!r.form_step(true));

        for (bad, code) in [
            (json!({"do": "remove", "step": 0}), code::REFUSED),
            (json!({"do": "remove", "step": 9}), code::INVALID_PARAMS),
            (json!({"do": "set", "step": 1, "place": 9, "value": "x"}), code::INVALID_PARAMS),
            (json!({"do": "add", "step": 1, "kind": "dance"}), code::INVALID_PARAMS),
            (json!({"do": "paint", "step": 1}), code::INVALID_PARAMS),
        ] {
            assert_eq!(ask(&mut r, m::RULES_STEP, at(bad.clone())).unwrap_err().code, code, "{bad}");
        }
        assert_eq!(r.text, SRC, "what is refused changes nothing");
    }
}
