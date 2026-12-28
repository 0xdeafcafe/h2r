//! What damage does to a model, in one answer (docs/apps/studio/model-tab.md,
//! "Damage"): its health and shields, its damage sections with what each
//! response does and how much damage brings it, and the look every region of
//! a variant takes in each damage state. Read from the Tags tool's document,
//! so an unsaved edit shows; every part carries its `tag.set` path.
//!
//! The arithmetic is the game's (`sim_objects::damage::section`): a hit on a
//! section takes `damage / (maximum_vitality * vitality_percentage)` off what
//! the section has left, and a response runs when what is left has come down
//! to its `damage_threshold` (1 untouched, 0 nothing left).
//!
//! [`plan`] is the same damage by part and state, as the Model screen's
//! table has it; [`edit`] changes it; [`hit`] says what a hit would do.
use std::collections::BTreeMap;

use map::TagId;
use serde_json::{Value, json};

use super::tag_api;
use super::tag_doc::TagDoc;
use super::App;
use hit::{Blow, Hurt};
use plan::{Plan, State, Step};

pub mod edit;
pub mod hit;
pub mod plan;

/// The most blows the picture keeps.
const BLOWS: usize = 4096;

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// Two decimals: the tag's `f32` values read back as they were typed.
fn round(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

/// A definition's word as people read it: `major_damage`, "major damage".
fn words(name: &str) -> String {
    name.replace('_', " ")
}

/// The name, or nothing for the empty string ID.
fn named(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

/// What the response does, one short clause each.
fn does(r: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(region) = named(&r["region"]) {
        out.push(format!("{region} becomes {}", words(text(&r["new_state"]))));
    }
    for (field, clause) in [
        ("transition_effect", "plays"),
        ("transition_damage_effect", "does damage with"),
        ("delay_effect", "plays while it waits"),
    ] {
        if let Some(tag) = named(&r[field]) {
            out.push(format!("{clause} {tag}"));
        }
    }
    for flag in rows(&r["flags"]).iter().map(text) {
        // These two say when it runs, not what it does.
        if !matches!(flag, "fires_under_threshold" | "only_on_special_death" | "only_not_on_special_death") {
            out.push(words(flag));
        }
    }
    if let Some(seat) = named(&r["ejecting_seat_label"]) {
        out.push(format!("empties the seat {seat}"));
    }
    if let Some(marker) = named(&r["destroyed_child_object_marker_name"]) {
        out.push(format!("destroys the object at {marker}"));
    }
    let constraint = text(&r["constraint_damage_type"]);
    if !constraint.is_empty() && constraint != "none" {
        let group = named(&r["constraint_group_name"]).map(|g| format!(" ({g})")).unwrap_or_default();
        out.push(format!("{}{group}", words(constraint)));
    }
    out
}

/// One response of a section that holds `vitality` points.
fn response(r: &Value, path: String, index: usize, vitality: f64) -> Value {
    let left = number(&r["damage_threshold"]);
    let flags: Vec<&str> = rows(&r["flags"]).iter().map(text).collect();
    // The single hit it asks for, as a share of the section
    // (`section::amount`: over it, or with the flag under it).
    let hit = number(&r["total_damage_threshold"]);
    let under = flags.contains(&"fires_under_threshold");
    let needs = (hit > 0.0 || under).then(|| {
        format!("only by a hit of {} {}", if under { "at most" } else { "more than" }, round(hit * vitality))
    });
    let does = does(r);
    let mut line = format!("at {}% left", round(left * 100.0));
    if vitality > 0.0 {
        line.push_str(&format!(" ({} damage)", round((1.0 - left) * vitality)));
    }
    if let Some(n) = &needs {
        line.push_str(&format!(", {n}"));
    }
    line.push_str(": ");
    line.push_str(&if does.is_empty() { "nothing".to_owned() } else { does.join(", ") });
    let delay = number(&r["response_delay"]);
    if delay > 0.0 {
        line.push_str(&format!(", after {} s", round(delay)));
    }
    let skip = number(&r["skip_fraction"]);
    if skip > 0.0 {
        line.push_str(&format!(", skipped {}% of the time", round(skip * 100.0)));
    }
    json!({
        "index": index,
        "path": path,
        "left": left,
        "damage": (vitality > 0.0).then(|| round((1.0 - left) * vitality)),
        "needs": needs,
        "region": named(&r["region"]),
        "state": named(&r["region"]).map(|_| &r["new_state"]),
        "does": does,
        "delay": delay,
        "skip": skip,
        "words": line,
    })
}

/// A region's choices in the variant, each with its share of the draws and
/// the look it takes in each damage state.
fn region_looks(r: &Value, path: &str) -> Value {
    let total: f64 = rows(&r["permutations"]).iter().map(|p| number(&p["probability"]).max(0.0)).sum();
    let choices: Vec<Value> = rows(&r["permutations"])
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let path = format!("{path}.permutations[{i}]");
            let probability = number(&p["probability"]);
            json!({
                "permutation": p["permutation"],
                "path": path,
                "probability": probability,
                "share": if total > 0.0 { round(probability.max(0.0) / total * 100.0) } else { 0.0 },
                "states": rows(&p["states"]).iter().enumerate().map(|(k, s)| json!({
                    "state": s["state"],
                    "permutation": s["permutation_name"],
                    "effect": s["looping_effect"],
                    "marker": named(&s["looping_effect_marker_name"]),
                    "when": s["property_flags"],
                    "path": format!("{path}.states[{k}]"),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({"region": r["region"], "path": path, "choices": choices})
}

/// The damage of `hlmt`, with the looks of its variant `variant`.
pub fn read(doc: &TagDoc, hlmt: TagId, variant: Option<usize>) -> Result<Value, String> {
    let tag = tag_api::read_tag(doc, hlmt)?;
    let fields = &tag["fields"];
    let mut notes: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let info = rows(&fields["new_damage_info"]).first();
    let base = "new_damage_info[0]";
    let mut health = Value::Null;
    let mut shields = Value::Null;
    let mut sections = Vec::new();
    // Region to the states its responses put it in, with the section's name.
    let mut put: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    if let Some(d) = info {
        let maximum = number(&d["maximum_vitality"]);
        health = json!({
            "path": base,
            "maximum": maximum,
            "stun_damage": d["minimum_stun_damage"],
            "stun_time": d["stun_time"],
            "recharge_time": d["recharge_time"],
            "recharge_to": d["recharge_fraction"],
            "flags": d["flags"],
        });
        lines.push(format!("health {}", round(maximum)));
        let shield = number(&d["maximum_shield_vitality"]);
        if shield > 0.0 {
            shields = json!({
                "path": base,
                "maximum": shield,
                "stun_damage": d["shield_minimum_stun_damage"],
                "stun_time": d["shield_stun_time"],
                "recharge_time": d["shield_recharge_time"],
                "damaged_below": d["shield_damaged_threshold"],
                "damaged_effect": d["shield_damaged_effect"],
                "depleted_effect": d["shield_depleted_effect"],
                "recharging_effect": d["shield_recharging_effect"],
            });
            lines.push(format!(
                "shields {}, back {} s after the last hit, over {} s",
                round(shield),
                round(number(&d["shield_stun_time"])),
                round(number(&d["shield_recharge_time"]))
            ));
        }
        for (i, s) in rows(&d["damage_sections"]).iter().enumerate() {
            let path = format!("{base}.damage_sections[{i}]");
            let share = number(&s["vitality_percentage"]);
            let vitality = maximum * share;
            let name = named(&s["name"]).map_or_else(|| format!("section {i}"), str::to_owned);
            let responses: Vec<Value> = rows(&s["instant_responses"])
                .iter()
                .enumerate()
                .map(|(k, r)| {
                    if let Some(region) = named(&r["region"]) {
                        put.entry(region.to_owned()).or_default().push((text(&r["new_state"]).to_owned(), name.clone()));
                    }
                    response(r, format!("{path}.instant_responses[{k}]"), k, vitality)
                })
                .collect();
            lines.extend(responses.iter().map(|r| format!("{name} {}", text(&r["words"]))));
            // A section that takes no share of the health is only broken by
            // what breaks the whole object.
            if share <= 0.0 && !responses.is_empty() {
                notes.push(format!("{name} takes no damage of its own: its responses run when the object breaks"));
            }
            sections.push(json!({
                "index": i,
                "name": name,
                "path": path,
                "share": share,
                "vitality": round(vitality),
                "flags": s["flags"],
                "stun_time": s["stun_time"],
                "recharge_time": s["recharge_time"],
                "materials": rows(&fields["materials"])
                    .iter()
                    .filter(|m| m["damage_section"].as_i64() == Some(i as i64))
                    .map(|m| m["material_name"].clone())
                    .collect::<Vec<_>>(),
                "responses": responses,
            }));
        }
    } else {
        notes.push("the model has no damage information: it takes no damage".into());
    }
    let variants = rows(&fields["variants"]);
    let shown = variant.unwrap_or(0);
    if variant.is_some() && shown >= variants.len() {
        return Err(format!("the model has {} variants, no {shown}", variants.len()));
    }
    let looks = variants.get(shown).map(|v| {
        let regions: Vec<Value> = rows(&v["regions"])
            .iter()
            .enumerate()
            .map(|(i, r)| region_looks(r, &format!("variants[{shown}].regions[{i}]")))
            .collect();
        for (region, states) in &put {
            let has = |state: &str| {
                regions
                    .iter()
                    .filter(|r| r["region"].as_str() == Some(region.as_str()))
                    .flat_map(|r| rows(&r["choices"]))
                    .flat_map(|c| rows(&c["states"]))
                    .any(|s| s["state"].as_str() == Some(state))
            };
            for (state, section) in states.iter().filter(|(s, _)| s != "default" && !has(s)) {
                notes.push(format!(
                    "{section} puts {region} in {}, which variant {} has no look for",
                    words(state),
                    text(&v["name"])
                ));
            }
        }
        json!({
            "index": shown,
            "name": v["name"],
            "path": format!("variants[{shown}]"),
            "regions": regions,
            "objects": rows(&v["objects"]).iter().enumerate().map(|(i, o)| json!({
                "marker": o["parent_marker"],
                "object": o["object"],
                "path": format!("variants[{shown}].objects[{i}]"),
            })).collect::<Vec<_>>(),
        })
    });
    notes.dedup();
    Ok(json!({
        "health": health,
        "shields": shields,
        "sections": sections,
        "variant": looks,
        "words": lines,
        "notes": notes,
    }))
}

/// The damage one hit with `with` does, before what it lands on takes any
/// off: a damage effect's most, what a projectile does when it lands and
/// when it goes off, a weapon's first barrel, or its blow when it has none.
pub fn damage_of(doc: &TagDoc, with: TagId) -> Option<f32> {
    follow(doc, with, 2).filter(|d| *d > 0.0)
}

fn follow(doc: &TagDoc, from: TagId, deep: u8) -> Option<f32> {
    let group = doc.tag(from)?.group;
    let tag = tag_api::read_tag(doc, from).ok()?;
    let f = &tag["fields"];
    let of = |v: &Value| {
        let next = tag_api::find_tag(doc, v.as_str()?)?;
        if deep == 0 { None } else { follow(doc, next, deep - 1) }
    };
    match &group.0 {
        b"jpt!" => {
            let most = match &f["damage_upper_bound"] {
                Value::Array(a) => a.iter().map(number).fold(0.0, f64::max),
                v => number(v),
            };
            Some(most.max(number(&f["damage_lower_bound"])) as f32)
        }
        b"proj" => {
            let all = [of(&f["impact_damage"]), of(&f["detonation_damage"])];
            all.iter().any(Option::is_some).then(|| all.into_iter().flatten().sum())
        }
        b"weap" => rows(&f["barrels"])
            .first()
            .and_then(|b| of(&b["projectile"]).or_else(|| of(&b["damage_effect"])))
            .or_else(|| of(&f["player_melee_damage"])),
        _ => None,
    }
}

/// What `step` does, in a line: `lf_wheel is major damage, plays …`.
pub fn step_words(step: &Step) -> String {
    let mut out = Vec::new();
    if let Some(part) = &step.part {
        out.push(format!("{part} is {}", step.state.words()));
    }
    for (what, v) in [
        ("plays", &step.plays),
        ("hurts what is near with", &step.hurts),
        ("throws out", &step.throws_out),
        ("breaks off what is at", &step.breaks_off),
    ] {
        if let Some(v) = v {
            out.push(format!("{what} {v}"));
        }
    }
    if let Some(b) = &step.breaks {
        let group = step.breaks_group.as_ref().map(|g| format!(" {g}")).unwrap_or_default();
        out.push(format!("{}{group}", words(b)));
    }
    if step.has("kills_object") {
        out.push("kills it".to_owned());
    }
    if out.is_empty() {
        out.push("nothing shows".to_owned());
    }
    if step.waits > 0.0 {
        out.push(format!("{} s later", round(f64::from(step.waits))));
    }
    out.join(", ")
}

/// The table as `model.damage.read` gives it: a row for the whole and one
/// for each part, and what is marked with the edits that put it right.
pub fn table(plan: &Plan) -> Value {
    let step = |part: Option<&str>, t: &Step| {
        json!({
            "section": plan.sections.get(t.section).map(|s| &s.name),
            "path": t.path(),
            "left": round(f64::from(t.left)),
            "when": plan.when(part, t),
            "does": step_words(t),
        })
    };
    let row = |part: Option<&str>| {
        let section = plan.section(part);
        let p = part.and_then(|n| plan.part(n));
        let mut states = serde_json::Map::new();
        for s in State::ALL {
            let steps = plan.steps(part, s);
            let version = p.and_then(|p| p.version(None, s));
            let shows = match s {
                State::New => p.and_then(|p| p.choice(None)).map(|c| json!(c.shows)),
                _ => version.map(|v| json!(v.shows)),
            };
            if steps.is_empty() && shows.is_none() {
                continue;
            }
            let steps: Vec<Value> = steps.into_iter().map(|t| step(part, t)).collect();
            let keeps = version.and_then(|v| v.keeps_playing.as_ref());
            states.insert(s.label().to_lowercase(), json!({"shows": shows, "keeps_playing": keeps, "steps": steps}));
        }
        json!({
            "part": part,
            "section": section.map(|s| &s.name),
            "share": section.map(|s| round(f64::from(s.share) * 100.0) / 100.0),
            "points": section.map(|s| round(f64::from(plan.points(s)))),
            "versions": p.map(|p| &p.versions),
            "states": states,
        })
    };
    let mut parts = vec![row(None)];
    parts.extend(plan.parts.iter().map(|p| row(Some(&p.name))));
    let warnings: Vec<Value> = plan
        .warnings()
        .iter()
        .map(|w| {
            json!({
                "part": w.part,
                "states": w.states,
                "words": w.words,
                "fix": w.offer.as_ref().map(|(name, edits)| json!({"name": name, "edits": edits})),
            })
        })
        .collect();
    json!({ "parts": parts, "warnings": warnings })
}

/// How hurt the model in the picture is, for `model.damage.hit`.
pub fn hurt_json(plan: &Plan, hurt: &Hurt) -> Value {
    let parts: Vec<Value> = plan
        .parts
        .iter()
        .map(|p| {
            let state = hurt.state(&p.name);
            let left = plan.section(Some(&p.name)).map(|s| (hurt.left(plan, s.index), plan.points(s)));
            let new = || p.choice(None).and_then(|c| c.shows.clone());
            let version = p.version(None, state).filter(|_| state != State::New);
            json!({
                "part": p.name,
                "state": state,
                "shows": version.map_or_else(new, |v| v.shows.clone()),
                "left": left.map(|(l, _)| round(f64::from(l))),
                "points": left.map(|(l, all)| round(f64::from(l * all))),
            })
        })
        .collect();
    let step = |c: &hit::Came| plan.sections.get(c.section)?.steps.get(c.step).map(step_words);
    json!({
        "whole": {
            "left": round(f64::from(hurt.whole)),
            "points": round(f64::from(hurt.whole * plan.health)),
            "dead": hurt.dead,
            "destroyed": hurt.destroyed,
        },
        "parts": parts,
        "came": hurt.came.iter().filter_map(step).collect::<Vec<_>>(),
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Does `blow` to the model in the picture `times` over, and shows it.
    pub fn model_blow(&mut self, tag: TagId, blow: Blow, times: usize) -> Result<(), String> {
        self.model_damage_plan(tag)?;
        let state = self.model_view.state_for(tag);
        // Setting all of it is a fresh start.
        if matches!(blow, Blow::Left(_)) {
            state.blows.clear();
        }
        if state.blows.len() + times > BLOWS {
            return Err(format!("{} hits are on it already: mend it first", state.blows.len()));
        }
        state.blows.extend(std::iter::repeat_n(blow, times));
        state.show_damage = true;
        Ok(())
    }

    /// The model in the picture is as new.
    pub fn model_mend(&mut self, tag: TagId) {
        self.model_view.state_for(tag).blows.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_response_says_when_it_runs_and_what_it_does() {
        let r = json!({
            "damage_threshold": 0.25,
            "total_damage_threshold": 0.0,
            "flags": ["kills_object"],
            "region": "hull",
            "new_state": "major_damage",
            "transition_effect": r"effe:invented\boom",
            "transition_damage_effect": null,
            "delay_effect": null,
            "ejecting_seat_label": "driver",
            "destroyed_child_object_marker_name": "",
            "constraint_damage_type": "none",
            "constraint_group_name": "",
            "response_delay": 2.0,
            "skip_fraction": 0.0,
        });
        let out = response(&r, "p".into(), 0, 200.0);
        assert_eq!(out["damage"], 150.0);
        assert_eq!(out["state"], "major_damage");
        assert_eq!(out["needs"], Value::Null);
        assert_eq!(
            out["words"],
            r"at 25% left (150 damage): hull becomes major damage, plays effe:invented\boom, kills object, empties the seat driver, after 2 s"
        );
    }

    #[test]
    fn a_response_that_asks_for_one_big_hit_says_so() {
        let mut r = json!({"damage_threshold": 0.0, "total_damage_threshold": 0.5, "flags": []});
        assert_eq!(response(&r, "p".into(), 0, 100.0)["needs"], "only by a hit of more than 50");
        r["flags"] = json!(["fires_under_threshold"]);
        assert_eq!(response(&r, "p".into(), 0, 100.0)["needs"], "only by a hit of at most 50");
        assert_eq!(response(&r, "p".into(), 0, 100.0)["words"], "at 0% left (100 damage), only by a hit of at most 50: nothing");
    }

    #[test]
    fn choices_give_their_share_of_the_draws() {
        let r = json!({"region": "head", "permutations": [
            {"permutation": "a", "probability": 1.0, "states": []},
            {"permutation": "b", "probability": 3.0, "states": [{"state": "destroyed", "permutation_name": "gone", "looping_effect": null, "looping_effect_marker_name": "", "property_flags": []}]},
        ]});
        let out = region_looks(&r, "variants[0].regions[0]");
        assert_eq!(out["choices"][0]["share"], 25.0);
        assert_eq!(out["choices"][1]["share"], 75.0);
        assert_eq!(out["choices"][1]["states"][0]["permutation"], "gone");
        assert_eq!(out["choices"][1]["states"][0]["path"], "variants[0].regions[0].permutations[1].states[0]");
    }
}
