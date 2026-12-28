//! `rules.options`, `rules.scenarios`, `rules.at` and the methods beside
//! them: what the Game types screen does with the open script
//! (docs/apps/studio/design/game-types.md), for agents. The script itself is
//! [`super::game_script`]'s. Each goes through the same functions of
//! `app::rules_edit` the screen's controls do.

use ::rules::form::{Declared, Holds};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::text_byte;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::rules_edit::cases::{Case, CaseRun, Origin, Outcome};
use crate::app::rules_edit::form::Light;
use crate::app::rules_edit::{self, RulesEditor};

/// The most completions `rules.at` answers.
const COMPLETIONS: usize = 40;

#[derive(Default)]
pub struct GameTypeScript;

const fn def(name: &'static str, summary: &'static str, params: &'static str, result: &'static str, example: &'static str) -> MethodDef {
    MethodDef { name, summary, params, result, example, planned: None }
}

const OPTIONS: &str = r#"{"options":"[{name,label,about,holds:number|time|switch|choice,default,words,unit,lo,hi,names?}]","light":"[{name:time_of_day|day_night|day_length,label,value:integer|null,words,lo,hi}]","problem":"string|null (why the script has none to read)","can_undo":"boolean"}"#;

const SCENARIOS: &str = r#"{"scenarios":"[{name,from:builtin|file,path?,run:{passed,expects,misses:[{words,line?}],refused?,ended,ticks,calls,current}|null}]"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::RULES_OPTIONS,
        "The open script's options with their labels, units, ranges and defaults, and the light its matches play under (time_of_day, day_night, day_length; value null leaves it to the map)",
        "{}",
        OPTIONS,
        "null",
    ),
    def(
        m::RULES_OPTION_SET,
        "Change what an option starts at: a number (seconds for a time), true or false, or a choice's name. Rewrites that one value of the text; shell undo takes it back",
        r#"{"name":"string","value":"number|boolean|string"}"#,
        OPTIONS,
        r#"{"name":"kill_points","value":2}"#,
    ),
    def(
        m::RULES_SETTING_SET,
        "Change a line of the script's settings block (time_of_day, day_night, day_length, or any setting a script may name): a number, true or false, or a choice's name (noon); null takes the line out",
        r#"{"name":"string","value":"number|boolean|string|null"}"#,
        OPTIONS,
        r#"{"name":"time_of_day","value":"noon"}"#,
    ),
    def(
        m::RULES_SCENARIOS,
        "The script's scenarios and how each last came out: a built-in's own, and the files in scenarios/ beside its file named for it. current is false when the text changed since the run",
        "{}",
        SCENARIOS,
        "null",
    ),
    def(
        m::RULES_SCENARIOS_RUN,
        "Run the script's scenarios on the fake game, or the one named, and judge each by its expect block or .expected file. A miss names the script's line. REFUSED with none to run",
        r#"{"name?":"string"}"#,
        r#"{"ran":"integer","passed":"integer","scenarios":"as rules.scenarios"}"#,
        "null",
    ),
    def(
        m::RULES_SCENARIOS_KEEP,
        "Play the generated match of seed (default 1, one minute at most) and keep it beside the script as a scenario that expects what it came to. REFUSED for a script with no file or a name taken",
        r#"{"name?":"string","seed?":"integer"}"#,
        r#"{"path":"string","left_out":"[string]","scenarios":"as rules.scenarios"}"#,
        r#"{"name":"first go","seed":3}"#,
    ),
    def(
        m::RULES_AT,
        "Hover, signature, completions, declaration, map name, uses, quick fixes and problems at a position in the open script (line and UTF-16 col count from one). Set jump to go to the declaration or map item",
        r#"{"line":"integer","col":"integer","jump?":"boolean"}"#,
        r#"{"hover":"string (markdown)|null","signature":"string|null","completions":"[{label,detail,map_name}]","declared":"{line,col}|null","map_name":"object|null","uses":"integer","fixes":"[string]","problems":"[{line,col,span:[start,end],severity,message,code}]"}"#,
        r#"{"line":4,"col":8}"#,
    ),
    def(
        m::RULES_RENAME,
        "Rename the name at a place and every use of it. REFUSED for a name the language owns or one taken",
        r#"{"line":"integer","col":"integer","name":"string"}"#,
        r#"{"changed":"boolean","dirty":"boolean"}"#,
        r#"{"line":4,"col":8,"name":"points_a_kill"}"#,
    ),
    def(
        m::RULES_FIX,
        "Make a quick fix at a place: number fix of rules.at's fixes (the first by default). REFUSED with none there",
        r#"{"line":"integer","col":"integer","fix?":"integer"}"#,
        r#"{"fixed":"string","dirty":"boolean"}"#,
        r#"{"line":8,"col":24}"#,
    ),
];

impl Provider for GameTypeScript {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !METHODS.iter().any(|d| d.name == method) {
            return None;
        }
        if matches!(method, m::RULES_AT | m::RULES_FIX) {
            app.sync_rules_names();
        }
        if method == m::RULES_AT {
            let p = P(params);
            return Some((|| {
                let byte = text_byte(&app.rules.text, &p)?;
                let answer = at(&mut app.rules, byte);
                if p.opt_bool("jump")?.unwrap_or(false) {
                    app.rules.go_to_definition(byte).map_err(refused)?;
                    if let Some(target) = app.rules.name_jump.take() {
                        app.open_script_target(target).map_err(refused)?;
                    }
                }
                Ok(answer)
            })());
        }
        Some(call(&mut app.rules, method, &P(params)))
    }
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn call(r: &mut RulesEditor, method: &str, p: &P) -> Reply {
    match method {
        m::RULES_OPTIONS => Ok(options(r)),
        m::RULES_OPTION_SET => {
            let name = p.str("name")?;
            let option = r.form_read().options.iter().find(|o| o.name == name).cloned();
            let Some(option) = option else {
                let why = r.form_read().problem.clone();
                return Err(refused(why.unwrap_or_else(|| format!("the script declares no option {name}"))));
            };
            let value = option_value(&option, p)?;
            r.set_option(name, value).map_err(refused)?;
            r.form.seal();
            Ok(options(r))
        }
        m::RULES_SETTING_SET => {
            let name = p.str("name")?;
            let value = setting_value(name, p)?;
            r.set_setting(name, value).map_err(refused)?;
            r.form.seal();
            Ok(options(r))
        }
        m::RULES_SCENARIOS => Ok(json!({ "scenarios": scenarios(r) })),
        m::RULES_SCENARIOS_RUN => {
            let (ran, passed) = r.cases_run(p.opt_str("name")?).map_err(refused)?;
            r.ask_pane = Some("scenarios");
            let list = r.cases_listed().to_vec();
            if let Some(fix) = list.iter().find_map(|case| r.score_fix(&case.name)) {
                r.jump(fix.byte);
            }
            Ok(json!({ "ran": ran, "passed": passed, "scenarios": scenarios(r) }))
        }
        m::RULES_SCENARIOS_KEEP => {
            r.refresh();
            let seed = p.opt_u64("seed")?.unwrap_or(1);
            let (path, left) = r.keep_match(p.opt_str("name")?.unwrap_or(""), seed).map_err(refused)?;
            Ok(json!({ "path": path.display().to_string(), "left_out": left, "scenarios": scenarios(r) }))
        }
        m::RULES_AT => {
            let byte = text_byte(&r.text, p)?;
            Ok(at(r, byte))
        }
        m::RULES_RENAME => {
            let byte = text_byte(&r.text, p)?;
            let edit = rules_edit::rename_edit(&r.text, byte, p.str("name")?).map_err(refused)?;
            let changed = edit.text != r.text;
            r.set_text(edit.text);
            Ok(json!({ "changed": changed, "dirty": r.dirty() }))
        }
        m::RULES_FIX => {
            let byte = text_byte(&r.text, p)?;
            let n = usize::try_from(p.opt_u64("fix")?.unwrap_or(0)).unwrap_or(usize::MAX);
            let fixes = r.fixes_at(byte);
            let Some(fix) = fixes.get(n) else {
                return Err(refused(match fixes.len() {
                    0 => "there is no quick fix there".to_owned(),
                    many => format!("there is no fix {n} there: it has {many}, from 0"),
                }));
            };
            let edit = rules_edit::apply_text_edits(&r.text, r.cursor, &fix.edits);
            let title = fix.title.clone();
            r.set_text(edit.text);
            Ok(json!({ "fixed": title, "dirty": r.dirty() }))
        }
        _ => unreachable!("checked against METHODS"),
    }
}

fn at(r: &mut RulesEditor, byte: usize) -> Value {
    r.refresh();
    let problems: Vec<Value> = r.analysis.diagnostics.iter().filter_map(|d| {
        let start = rules_edit::byte_at(&r.text, d.range.start);
        let end = rules_edit::byte_at(&r.text, d.range.end).max(start);
        (start..=end).contains(&byte).then(|| json!({
            "line": d.range.start.line + 1,
            "col": d.range.start.character + 1,
            "span": [start, end],
            "severity": rules_edit::severity_name(d.severity),
            "message": d.message,
            "code": d.code,
        }))
    }).collect();
    let completions: Vec<Value> = r
        .completions_of(byte)
        .into_iter()
        .take(COMPLETIONS)
        .map(|c| json!({ "label": c.label, "detail": c.detail, "map_name": c.map_name }))
        .collect();
    let declared = rules_edit::definition_at(&r.text, byte).map(|at| {
        let p = rules_edit::position_at(&r.text, at);
        json!({ "line": p.line + 1, "col": p.character + 1 })
    });
    json!({
        "hover": r.hover_at(byte),
        "signature": r.signature_at(byte),
        "completions": completions,
        "declared": declared,
        "map_name": r.level_name_at(byte),
        "uses": rules_edit::occurrences(&r.text, byte).len(),
        "fixes": r.fixes_at(byte).into_iter().map(|f| f.title).collect::<Vec<_>>(),
        "problems": problems,
    })
}

fn whole(p: &P) -> Option<i32> {
    p.get("value").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok())
}

fn bad_value(what: &str) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, format!("value: expected {what}"))
}

fn option_value(o: &Declared, p: &P) -> Result<i32, agent_proto::RpcError> {
    match (o.holds, p.get("value")) {
        (Holds::Switch, Some(Value::Bool(on))) => Ok(i32::from(*on)),
        (Holds::Switch, _) => Err(bad_value("true or false")),
        (Holds::Choice, Some(Value::String(name))) => o
            .names
            .iter()
            .position(|n| n == name)
            .and_then(|i| i32::try_from(i).ok())
            .map(|i| o.lo + i)
            .ok_or_else(|| bad_value(&format!("one of {}", o.names.join(", ")))),
        (Holds::Choice, _) => Err(bad_value(&format!("one of {}", o.names.join(", ")))),
        _ => whole(p).ok_or_else(|| bad_value("a whole number")),
    }
}

/// A setting's value on the wire: `None` for null, which takes it out.
fn setting_value(name: &str, p: &P) -> Result<Option<i32>, agent_proto::RpcError> {
    let row = ::rules::settings::named(name).map(|(_, row)| row);
    match p.get("value") {
        None => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(i32::from(*on))),
        Some(Value::String(word)) => row.and_then(|r| r.choice(word)).map(Some).ok_or_else(|| {
            let names: Vec<&str> = row.map(|r| r.kind.names().iter().map(|n| n.name).collect()).unwrap_or_default();
            bad_value(&if names.is_empty() { "a number, true or false".to_owned() } else { format!("one of {}, or a number", names.join(", ")) })
        }),
        Some(_) => whole(p).map(Some).ok_or_else(|| bad_value("a whole number")),
    }
}

fn light(l: &Light) -> Value {
    json!({
        "name": l.name, "label": l.label, "value": l.value,
        "words": l.value.map_or_else(|| "As the Map".to_owned(), |v| l.words(v)),
        "lo": l.lo, "hi": l.hi,
    })
}

fn options(r: &mut RulesEditor) -> Value {
    let read = r.form_read();
    let options: Vec<Value> = read
        .options
        .iter()
        .map(|o| {
            let mut v = json!({
                "name": o.name, "label": o.label, "about": o.about, "holds": o.holds,
                "default": o.default, "words": o.words(o.default), "unit": o.unit(), "lo": o.lo, "hi": o.hi,
            });
            if !o.names.is_empty() {
                v["names"] = json!(o.names);
            }
            v
        })
        .collect();
    let light: Vec<Value> = read.light.iter().map(light).collect();
    let problem = read.problem.clone();
    json!({ "options": options, "light": light, "problem": problem, "can_undo": r.form.can(&r.text).0 })
}

fn scenarios(r: &mut RulesEditor) -> Vec<Value> {
    let list: Vec<Case> = r.cases_listed().to_vec();
    list.iter()
        .map(|c| {
            let run = r.cases.run_of(&c.name).map(|run| run_json(run, r.case_is_now(run)));
            let mut v = json!({ "name": c.name, "run": run });
            match &c.from {
                Origin::Builtin(_) => v["from"] = json!("builtin"),
                Origin::File(path) => {
                    v["from"] = json!("file");
                    v["path"] = json!(path.display().to_string());
                }
            }
            v
        })
        .collect()
}

fn run_json(run: &CaseRun, current: bool) -> Value {
    let (misses, refused) = match &run.outcome {
        Outcome::Passed => (json!([]), None),
        Outcome::Failed(misses) => (json!(misses), None),
        Outcome::Refused(why) => (json!([]), Some(why)),
    };
    let mut v = json!({
        "passed": run.passed(), "expects": run.expects, "misses": misses,
        "ended": run.ended, "ticks": run.ticks, "calls": run.calls, "current": current,
    });
    if let Some(why) = refused {
        v["refused"] = json!(why);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(name: &str) -> RulesEditor {
        let mut r = RulesEditor::default();
        r.open_starter(name).unwrap();
        r
    }

    fn ask(r: &mut RulesEditor, method: &str, params: Value) -> Reply {
        call(r, method, &P(&params))
    }

    #[test]
    fn options_are_read_and_set_by_their_own_kind_of_value() {
        let mut r = opened("Slayer");
        let v = ask(&mut r, m::RULES_OPTIONS, json!({})).unwrap();
        assert_eq!((v["options"][0]["name"].clone(), v["options"][0]["holds"].clone()), (json!("kill_points"), json!("number")));
        assert_eq!(v["light"][0]["words"], "As the Map");
        let v = ask(&mut r, m::RULES_OPTION_SET, json!({"name": "kill_points", "value": 3})).unwrap();
        assert_eq!((v["options"][0]["default"].clone(), v["can_undo"].clone()), (json!(3), json!(true)));
        ask(&mut r, m::RULES_OPTION_SET, json!({"name": "death_costs", "value": true})).unwrap();
        assert!(r.text.contains("option death_costs: bool = true "));
        for (name, value, code) in [
            ("kill_points", json!(9), code::REFUSED),
            ("kill_points", json!("two"), code::INVALID_PARAMS),
            ("death_costs", json!(1), code::INVALID_PARAMS),
            ("nope", json!(1), code::REFUSED),
        ] {
            assert_eq!(ask(&mut r, m::RULES_OPTION_SET, json!({"name": name, "value": value})).unwrap_err().code, code, "{name}");
        }
    }

    #[test]
    fn the_time_of_day_is_set_by_name_or_hour_and_null_leaves_it_to_the_map() {
        let mut r = opened("Slayer");
        let v = ask(&mut r, m::RULES_SETTING_SET, json!({"name": "time_of_day", "value": "noon"})).unwrap();
        assert_eq!((v["light"][0]["value"].clone(), v["light"][0]["words"].clone()), (json!(12), json!("Noon")));
        ask(&mut r, m::RULES_SETTING_SET, json!({"name": "day_night", "value": true})).unwrap();
        let v = ask(&mut r, m::RULES_SETTING_SET, json!({"name": "time_of_day", "value": null})).unwrap();
        assert_eq!((v["light"][0]["value"].clone(), v["light"][1]["value"].clone()), (Value::Null, json!(1)));
        let e = ask(&mut r, m::RULES_SETTING_SET, json!({"name": "time_of_day", "value": "teatime"})).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
    }

    #[test]
    fn scenarios_are_listed_run_and_judged() {
        let mut r = opened("Slayer");
        let v = ask(&mut r, m::RULES_SCENARIOS, json!({})).unwrap();
        assert_eq!((v["scenarios"][0]["name"].clone(), v["scenarios"][0]["run"].clone()), (json!("slayer_scoring"), Value::Null));
        let v = ask(&mut r, m::RULES_SCENARIOS_RUN, json!({})).unwrap();
        assert_eq!((v["ran"].clone(), v["passed"].clone()), (json!(1), json!(1)));
        ask(&mut r, m::RULES_OPTION_SET, json!({"name": "suicide_costs", "value": false})).unwrap();
        let v = ask(&mut r, m::RULES_SCENARIOS, json!({})).unwrap();
        assert_eq!(v["scenarios"][0]["run"]["current"], false);
        let v = ask(&mut r, m::RULES_SCENARIOS_RUN, json!({"name": "slayer_scoring"})).unwrap();
        assert_eq!(v["passed"], 0);
        assert!(v["scenarios"][0]["run"]["misses"][0]["line"].as_u64().is_some(), "{v}");
        assert_eq!(ask(&mut r, m::RULES_SCENARIOS_KEEP, json!({})).unwrap_err().code, code::REFUSED);
    }

    #[test]
    fn a_place_says_what_it_is_and_its_name_can_change() {
        let mut r = RulesEditor::default();
        // Line 4 of a blank script: `option kill_points: int ...`.
        let v = ask(&mut r, m::RULES_AT, json!({"line": 4, "col": 10})).unwrap();
        assert_eq!(v["uses"], 2, "{v}");
        assert!(v["hover"].is_string());
        assert_eq!(v["declared"]["line"], 4);
        ask(&mut r, m::RULES_RENAME, json!({"line": 4, "col": 10, "name": "points"})).unwrap();
        assert!(r.text.contains("option points:") && r.text.contains("score(killer, points)"));
        assert_eq!(ask(&mut r, m::RULES_FIX, json!({"line": 4, "col": 10})).unwrap_err().code, code::REFUSED);
        assert_eq!(ask(&mut r, m::RULES_AT, json!({"line": 0, "col": 1})).unwrap_err().code, code::INVALID_PARAMS);
    }

    #[test]
    fn a_misspelt_name_is_put_right_by_its_fix() {
        let mut r = RulesEditor::default();
        r.set_text(r.text.replace("score(killer, kill_points)", "score(killer, kill_point)"));
        let line = r.text.lines().position(|l| l.contains("score(")).unwrap() + 1;
        let col = r.text.lines().nth(line - 1).unwrap().find("kill_point").unwrap() + 2;
        let v = ask(&mut r, m::RULES_AT, json!({"line": line, "col": col})).unwrap();
        assert!(!v["fixes"].as_array().unwrap().is_empty(), "{v}");
        ask(&mut r, m::RULES_FIX, json!({"line": line, "col": col})).unwrap();
        assert!(r.text.contains("score(killer, kill_points)"), "{}", r.text);
    }
}
