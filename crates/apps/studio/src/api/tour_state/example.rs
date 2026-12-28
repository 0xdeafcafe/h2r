//! The shared project for drawing replays. The inputs here are ordinary
//! Studio calls. The package and all material read from the level live
//! in this isolated serve process's data directory.

use std::path::{Component, Path};

use agent_proto::RpcError;
use serde::Deserialize;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::app::SaveTarget;

use super::super::{Api, MethodDef, Reply, docs, err};
use super::example_assets;

const PACKAGE: &str = "canyon-night";
const LEVEL: &str = "coagulation";
const WARTHOG: &str = r"vehi:objects\vehicles\warthog\warthog";
const MODEL: &str = r"hlmt:objects\vehicles\warthog\warthog";
const RULES_CASE: &str = "oddball_time_held";

pub(in crate::api) const METHOD: MethodDef = MethodDef {
    name: "tour.example",
    summary: "Build the drawing tour's Canyon night package in the isolated data directory with Studio's own editing calls. Workspace closes the example tabs and returns to Home with the package ready. Project keeps the example tabs with World in front.",
    params: r#"{"profile?":"workspace|project (default project)"}"#,
    result: r#"{"profile":"workspace|project","package":"string","usable":"boolean","issues":[{stage,method,message,code}],"state":"shell.tabs","assets":"{level,vehicle,model,rules,volume,placements,picture_file}"}"#,
    example: r#"{"profile":"workspace"}"#,
    planned: None,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Profile {
    Workspace,
    #[default]
    Project,
}

impl Profile {
    fn name(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Project => "project",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    #[serde(default)]
    profile: Profile,
}

struct Replay<'a> {
    api: &'a mut Api,
    app: &'a mut App,
    issues: Vec<Value>,
}

impl Replay<'_> {
    fn required(&mut self, method: &'static str, params: Value) -> Reply {
        self.api
            .call(self.app, method, params)
            .map_err(|mut error| {
                error.message = format!("tour.example could not run {method}: {}", error.message);
                error
            })
    }

    fn optional(&mut self, stage: &str, method: &'static str, params: Value) -> Option<Value> {
        match self.api.call(self.app, method, params) {
            Ok(reply) => Some(reply),
            Err(error) => {
                self.issue(stage, method, error);
                None
            }
        }
    }

    fn issue(&mut self, stage: &str, method: &str, error: RpcError) {
        self.issues.push(json!({
            "stage": stage, "method": method, "message": error.message, "code": error.code,
        }));
    }

    fn save_level(&mut self) {
        if self.app.save_target() == SaveTarget::EditTarget(PACKAGE.into()) {
            self.optional("level", m::DOC_SAVE, json!({"doc": "map"}));
        } else {
            self.issue(
                "level",
                m::DOC_SAVE,
                err(
                    code::REFUSED,
                    "The level is not bound to the example package",
                ),
            );
        }
    }
}

pub(in crate::api) fn call(api: &mut Api, app: &mut App, params: Value) -> Reply {
    if !api.isolated_serve() {
        return Err(err(
            code::REFUSED,
            "The example project requires an isolated serve process",
        ));
    }
    let request: Request = serde_json::from_value(params)
        .map_err(|e| err(code::INVALID_PARAMS, format!("tour.example: {e}")))?;
    let data = app.data_root();
    docs::outside_git(&data.join(PACKAGE))?;
    for folder in [&data, &data.join("packages")] {
        if let Ok(real) = folder.canonicalize() {
            docs::outside_git(&real.join(PACKAGE))?;
        }
    }
    let mut replay = Replay {
        api,
        app,
        issues: Vec::new(),
    };
    replay.required(m::SHELL_OPEN, json!({"map": LEVEL}))?;
    // The creation call refuses a pre-existing package. The example must own
    // this package before any call can write the sample edits into it.
    replay.required(m::PACKAGE_NEW, json!({"id":PACKAGE, "name":"Canyon night"}))?;
    replay.required(m::PACKAGE_TARGET, json!({"id":PACKAGE}))?;

    set_vehicle(&mut replay, 7.25, 1.4);
    let (placements, volume) = place_examples(&mut replay);
    let mut picture_file = None;
    example_assets::seed(|method, params| {
        let reply = replay.optional("assets", method, params)?;
        if method == m::PIXELS_SAVE {
            picture_file = reply["source"]
                .as_str()
                .and_then(package_relative)
                .map(|path| {
                    replay
                        .app
                        .data_root()
                        .join("packages")
                        .join(PACKAGE)
                        .join(path)
                });
        }
        Some(reply)
    });
    replay.save_level();
    let rules = make_rules(&mut replay);
    close_example_tabs(&mut replay, request.profile);
    if request.profile == Profile::Project {
        present_project(&mut replay, rules.as_deref());
    }

    let state = replay.required(m::SHELL_TABS, json!({}))?;
    Ok(json!({
        "profile": request.profile.name(),
        "package": PACKAGE,
        "usable": true,
        "issues": replay.issues,
        "state": state,
        "assets": {
            "level": LEVEL, "vehicle": WARTHOG, "model": MODEL, "rules": rules,
            "volume": volume, "placements": placements, "picture_file": picture_file,
        }
    }))
}

fn package_relative(value: &str) -> Option<&Path> {
    let path = Path::new(value);
    (!value.is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then_some(path)
}

fn set_vehicle(replay: &mut Replay<'_>, speed: f64, radius: f64) {
    for (field, value) in [
        ("maximum_forward_speed", speed),
        ("seats[0].entry_radius", radius),
    ] {
        replay.optional(
            "vehicle",
            m::TAG_SET,
            json!({
                "tag": WARTHOG, "path": field, "value": value,
            }),
        );
    }
}

fn first_placement(reply: &Value, name: Option<&str>) -> Option<(u64, [f64; 3])> {
    reply.as_array()?.iter().find_map(|item| {
        if let Some(name) = name
            && !item["label"].as_str()?.to_ascii_lowercase().contains(name)
        {
            return None;
        }
        let index = item["index"].as_u64()?;
        let point = serde_json::from_value(item["position"].clone()).ok()?;
        Some((index, point))
    })
}

/// Copy real placements and use their coordinates to give the sample
/// volume a nearby centre. The offsets and box sizes are invented here.
fn place_examples(replay: &mut Replay<'_>) -> (Vec<Value>, Option<u64>) {
    let growth_off = replay
        .optional("level", m::SHELL_MENUS, json!({"match":"allow-growth"}))
        .and_then(|menus| {
            menus["items"]
                .as_array()?
                .iter()
                .find(|item| item["id"] == "allow-growth")?["current"]
                .as_bool()
        })
        == Some(false);
    let growth_changed = growth_off
        && replay
            .optional("level", m::SHELL_MENU, json!({"item":"allow-growth"}))
            .is_some();

    let mut added = Vec::new();
    let mut centre = [0.0, 0.0, 2.0];
    for (block, name, offset) in [
        ("scenery", None, [2.0, 4.0, 0.0]),
        ("netgame_equipment", Some("warthog"), [4.0, 3.0, 0.0]),
    ] {
        let Some((index, [x, y, z])) = replay
            .optional("level", m::SCENARIO_LIST, json!({"block":block}))
            .as_ref()
            .and_then(|reply| first_placement(reply, name))
        else {
            replay.issue(
                "level",
                m::SCENARIO_ADD,
                err(
                    code::NO_DOCUMENT,
                    format!("No matching {block} placement to copy"),
                ),
            );
            continue;
        };
        centre = [x + 1.0, y + 1.0, z + 1.5];
        let position = [x + offset[0], y + offset[1], z + offset[2]];
        if let Some(reply) = replay.optional(
            "level",
            m::SCENARIO_ADD,
            json!({
                "block":block,"like":index,"position":position
            }),
        ) {
            added.push(json!({"block":block,"index":reply["index"]}));
        }
    }

    let volume = replay
        .optional(
            "level",
            m::VOLUME_ADD,
            json!({"center":centre,"size":[6,4,3]}),
        )
        .and_then(|reply| reply["index"].as_u64());
    replay.optional("level", m::VOLUME_SELECT, json!({}));
    if growth_changed {
        replay.optional("level", m::SHELL_MENU, json!({"item":"allow-growth"}));
    }
    (added, volume)
}

/// Change the built-in's award while leaving its scenario's expectation
/// intact. Keep the edit as a genuine Canyon night rules item.
fn make_rules(replay: &mut Replay<'_>) -> Option<String> {
    replay.optional(
        "rules",
        m::RULES_OPEN,
        json!({"starter":"Oddball","discard":true}),
    )?;
    change_award(replay, "score(p, 1)", "score(p, 2)")?;
    let saved = replay.optional("rules", m::RULES_SAVE, json!({"reload":false}))?;
    run_rules_case(replay);
    saved["path"].as_str().map(str::to_owned)
}

fn change_award(replay: &mut Replay<'_>, old: &str, new: &str) -> Option<Value> {
    let draft = replay.optional("rules", m::RULES_GET, json!({"text":true}))?;
    let Some(line) = draft["text"]
        .as_str()
        .and_then(|text| unique_line(text, old))
    else {
        replay.issue(
            "rules",
            m::RULES_SET,
            err(
                code::REFUSED,
                format!("No unique Oddball award line {old:?}"),
            ),
        );
        return None;
    };
    replay.optional(
        "rules",
        m::RULES_SET,
        json!({"line":line,"was":old,"source":new}),
    )
}

fn unique_line(text: &str, want: &str) -> Option<usize> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim() == want);
    let (index, _) = lines.next()?;
    lines.next().is_none().then_some(index + 1)
}

fn run_rules_case(replay: &mut Replay<'_>) {
    let Some(report) = replay.optional("rules", m::RULES_SCENARIOS_RUN, json!({"name":RULES_CASE}))
    else {
        return;
    };
    let failed = report["scenarios"].as_array().is_some_and(|cases| {
        cases.iter().any(|case| {
            case["name"] == RULES_CASE
                && case["run"]["misses"]
                    .as_array()
                    .is_some_and(|misses| !misses.is_empty())
        })
    });
    if !failed {
        replay.issue(
            "rules",
            m::RULES_SCENARIOS_RUN,
            err(
                code::FAILED,
                "The expected Oddball scenario miss did not appear",
            ),
        );
    }
}

/// A drawing-specific recipe gets the persisted package and may open its
/// own tabs. The project profile keeps the map for the four-tab example.
fn close_example_tabs(replay: &mut Replay<'_>, profile: Profile) {
    let Some(state) = replay.optional("workspace", m::SHELL_TABS, json!({})) else {
        return;
    };
    // Link pages and the map's lenses are not in the document list.
    for tab in state["frame"]["strip"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
    {
        let Some(key) = tab["key"].as_str() else {
            continue;
        };
        if !matches!(key, "home" | "world")
            && !state["tabs"]
                .as_array()
                .is_some_and(|docs| docs.iter().any(|doc| doc["key"] == key))
        {
            replay.optional(
                "workspace",
                m::SHELL_CLOSE,
                json!({"page":key,"discard":true}),
            );
        }
    }
    for tab in state["tabs"].as_array().into_iter().flatten().rev() {
        let Some(id) = tab["doc"].as_str() else {
            continue;
        };
        if tab["key"] != "world" || profile == Profile::Workspace {
            replay.optional(
                "workspace",
                m::SHELL_CLOSE,
                json!({"doc":id,"discard":true}),
            );
        }
    }
    if profile == Profile::Workspace {
        replay.optional("workspace", m::SHELL_OPEN, json!({"page":"home"}));
    }
}

fn present_project(replay: &mut Replay<'_>, rules: Option<&str>) {
    replay.optional("workspace", m::SHELL_OPEN, json!({"tag":WARTHOG}));
    set_vehicle(replay, 8.0, 1.5);
    if let Some(path) = rules
        && replay
            .optional(
                "workspace",
                m::RULES_OPEN,
                json!({"path":path,"discard":true}),
            )
            .is_some()
    {
        change_award(replay, "score(p, 2)", "score(p, 3)");
        run_rules_case(replay);
        replay.optional("workspace", m::SHELL_OPEN, json!({"page":"rules"}));
    }
    replay.optional("workspace", m::SHELL_OPEN, json!({"tag":MODEL}));
    replay.optional("workspace", m::SHELL_OPEN, json!({"page":"world"}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_example_is_available_only_to_isolated_serve() {
        let mut app = App::new();
        let mut ordinary = Api::new();
        assert!(
            !ordinary
                .methods()
                .iter()
                .any(|method| method.name == METHOD.name)
        );
        assert_eq!(
            ordinary
                .call(&mut app, METHOD.name, json!({}))
                .unwrap_err()
                .code,
            code::METHOD_NOT_FOUND
        );
        let mut isolated = Api::isolated();
        assert!(
            isolated
                .methods()
                .iter()
                .any(|method| method.name == METHOD.name)
        );
        assert_eq!(
            isolated
                .call(&mut app, METHOD.name, json!({"profile":"invalid"}))
                .unwrap_err()
                .code,
            code::INVALID_PARAMS
        );
    }

    #[test]
    fn tour_example_anchors_edits_to_a_unique_line_and_a_matching_placement() {
        assert_eq!(unique_line("\n   score(p, 1)\n", "score(p, 1)"), Some(2));
        assert_eq!(unique_line("score(p, 1)\nscore(p, 1)", "score(p, 1)"), None);
        let sample = json!([
            {"index":0,"label":"ghost","position":[1,2,3]},
            {"index":1,"label":"red Warthog","position":[4,5,6]}
        ]);
        assert_eq!(
            first_placement(&sample, Some("warthog")),
            Some((1, [4.0, 5.0, 6.0]))
        );
        assert_eq!(first_placement(&sample, Some("mongoose")), None);
    }
}
