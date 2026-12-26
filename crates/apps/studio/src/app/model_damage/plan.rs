//! A model's damage as the Model screen's table shows it: a row for the
//! whole and one for each part, and what each shows when it is new, a
//! little, half, badly hurt and gone (docs/apps/studio/model-tab.md,
//! "The table"). Read from the `hlmt` the Tags tool holds.
//!
//! The tag keeps it another way round. Its damage sections are what gets
//! hit; a section's responses, in order, put a part (a region) in a state;
//! and a look (a variant) says which version (permutation) a part shows in
//! that state. A part's own section is the one most of its steps are in.

use map::TagId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{named, number, rows, text};
use crate::app::{tag_api, tag_doc::TagDoc};

/// How hurt a part is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    #[serde(alias = "default")]
    New,
    #[serde(alias = "minor_damage")]
    Minor,
    #[serde(alias = "medium_damage")]
    Medium,
    #[serde(alias = "major_damage")]
    Major,
    Destroyed,
}

impl State {
    pub const ALL: [Self; 5] = [
        Self::New,
        Self::Minor,
        Self::Medium,
        Self::Major,
        Self::Destroyed,
    ];

    /// The tag's word for it.
    pub fn id(self) -> &'static str {
        [
            "default",
            "minor_damage",
            "medium_damage",
            "major_damage",
            "destroyed",
        ][self as usize]
    }

    /// The table's heading.
    pub fn label(self) -> &'static str {
        ["New", "Minor", "Medium", "Major", "Destroyed"][self as usize]
    }

    /// In a sentence: `lf_wheel, major damage`.
    pub fn words(self) -> &'static str {
        [
            "new",
            "minor damage",
            "medium damage",
            "major damage",
            "destroyed",
        ][self as usize]
    }

    fn parse(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.id() == id)
            .unwrap_or_default()
    }

    /// How much is left when a new step brings it, unless another is given.
    pub fn usual(self) -> f32 {
        [1.0, 0.75, 0.5, 0.25, 0.0][self as usize]
    }
}

/// One response: when so much of its section is left, this happens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub section: usize,
    pub index: usize,
    /// The part it changes, and to what.
    pub part: Option<String>,
    pub state: State,
    /// What is left of the section when it comes: 1 untouched, 0 nothing.
    pub left: f32,
    /// `receives_all_damage`, `receives_area_effect_damage` or `receives_local_damage`.
    pub hit_by: String,
    pub plays: Option<String>,
    pub at: Option<String>,
    pub hurts: Option<String>,
    pub hurts_at: Option<String>,
    /// Seconds before it comes, and what plays meanwhile.
    pub waits: f32,
    pub waits_plays: Option<String>,
    pub waits_at: Option<String>,
    /// How often it does not come, 0 to 1.
    pub skip: f32,
    /// The single hit it asks for, as a share of the section.
    pub needs: f32,
    pub flags: Vec<String>,
    pub throws_out: Option<String>,
    /// The tag's word for what lets go, none for nothing.
    pub breaks: Option<String>,
    pub breaks_group: Option<String>,
    pub breaks_off: Option<String>,
}

impl Step {
    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    /// Its element, as `tag.set` takes it.
    pub fn path(&self) -> String {
        format!(
            "new_damage_info[0].damage_sections[{}].instant_responses[{}]",
            self.section, self.index
        )
    }

    fn read(section: usize, index: usize, r: &Value) -> Self {
        let name = |k: &str| named(&r[k]).map(str::to_owned);
        let n = |k: &str| number(&r[k]) as f32;
        Self {
            section,
            index,
            part: name("region"),
            state: State::parse(text(&r["new_state"])),
            left: n("damage_threshold"),
            hit_by: text(&r["response_type"]).to_owned(),
            plays: name("transition_effect"),
            at: name("effect_marker_name"),
            hurts: name("transition_damage_effect"),
            hurts_at: name("damage_effect_marker_name"),
            waits: n("response_delay"),
            waits_plays: name("delay_effect"),
            waits_at: name("delay_effect_marker_name"),
            skip: n("skip_fraction"),
            needs: n("total_damage_threshold"),
            flags: words(&r["flags"]),
            throws_out: name("ejecting_seat_label"),
            breaks: name("constraint_damage_type").filter(|b| b != "none"),
            breaks_group: name("constraint_group_name"),
            breaks_off: name("destroyed_child_object_marker_name"),
        }
    }
}

/// What gets hit: a share of the health and its steps, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub index: usize,
    pub name: String,
    pub share: f32,
    pub flags: Vec<String>,
    /// Seconds after a hit before it mends, and to come all the way back.
    pub mends_after: f32,
    pub all_back_in: f32,
    /// The materials a hit on which is a hit on it.
    pub hit_by: Vec<String>,
    pub steps: Vec<Step>,
}

impl Section {
    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    pub fn path(&self) -> String {
        format!("new_damage_info[0].damage_sections[{}]", self.index)
    }
}

/// What a part shows in one state.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// None draws nothing.
    pub shows: Option<String>,
    /// The effect that plays as long as it is so, and where.
    pub keeps_playing: Option<String>,
    pub keeps_at: Option<String>,
    pub path: String,
}

/// One of the versions a look draws for a part when it is new.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub shows: Option<String>,
    pub chance: f32,
    pub path: String,
    /// For each [`State`]; [`State::New`]'s only where the tag has one.
    pub hurt: [Option<Version>; 5],
}

/// A part of the model.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    /// The section that is mostly its own.
    pub section: Option<usize>,
    /// Every version the model has of it.
    pub versions: Vec<String>,
    /// What the look draws for it; empty when the look leaves it out.
    pub choices: Vec<Choice>,
}

impl Part {
    /// The choice drawn: `shown`, else the likeliest.
    pub fn choice(&self, shown: Option<&str>) -> Option<&Choice> {
        let is = |c: &&Choice| shown.is_some() && c.shows.as_deref() == shown;
        self.choices.iter().find(is).or_else(|| {
            self.choices
                .iter()
                .fold(None, |best: Option<&Choice>, c| match best {
                    Some(b) if b.chance >= c.chance => Some(b),
                    _ => Some(c),
                })
        })
    }

    /// The version it shows in `state` when `shown` is its new one.
    pub fn version(&self, shown: Option<&str>, state: State) -> Option<&Version> {
        self.choice(shown)?.hurt[state as usize].as_ref()
    }

    /// A version named for `state`: `major`, `base_major`, `major_damage`.
    pub fn named_for(&self, state: State) -> Option<&str> {
        let word = ["base", "minor", "medium", "major", "destroyed"][state as usize];
        let fits = |v: &&String| v.split(['_', ' ', '-']).any(|w| w == word) && !v.contains("blur");
        let exact = self.versions.iter().find(|v| *v == word);
        exact
            .or_else(|| self.versions.iter().find(fits))
            .map(String::as_str)
    }
}

/// Something the table marks, with the edits that put it right.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    /// None is the whole.
    pub part: Option<String>,
    pub states: Vec<State>,
    pub words: String,
    /// The button's words and what it does.
    pub offer: Option<(&'static str, Vec<super::edit::Edit>)>,
}

/// The damage of a model, with one look's versions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The model has damage information. Without it nothing hurts it.
    pub known: bool,
    pub health: f32,
    pub shield: f32,
    pub mends_after: f32,
    pub all_back_in: f32,
    pub flags: Vec<String>,
    pub sections: Vec<Section>,
    /// The section that stands for the whole: nothing hits it, and it goes
    /// when all the health does.
    pub whole: Option<usize>,
    /// Where a hit goes that no section's material takes.
    pub elsewhere: Option<usize>,
    pub parts: Vec<Part>,
    pub look: Option<usize>,
    pub materials: Vec<String>,
    /// Seats and how much of a hit on whoever sits there reaches them.
    pub seats: Vec<(String, f32)>,
    /// What can break off or come loose.
    pub groups: Vec<String>,
}

/// The names a definition's flag list has set.
fn words(v: &Value) -> Vec<String> {
    rows(v).iter().map(|f| text(f).to_owned()).collect()
}

fn version(s: &Value, path: String) -> Version {
    Version {
        shows: named(&s["permutation_name"]).map(str::to_owned),
        keeps_playing: named(&s["looping_effect"]).map(str::to_owned),
        keeps_at: named(&s["looping_effect_marker_name"]).map(str::to_owned),
        path,
    }
}

fn choice(p: &Value, path: String) -> Choice {
    let mut hurt: [Option<Version>; 5] = Default::default();
    for (k, s) in rows(&p["states"]).iter().enumerate() {
        // A version with a property is for a wheel that turns fast or a
        // shield that is up.
        let slot = &mut hurt[State::parse(text(&s["state"])) as usize];
        if rows(&s["property_flags"]).is_empty() && slot.is_none() {
            *slot = Some(version(s, format!("{path}.states[{k}]")));
        }
    }
    Choice {
        shows: named(&p["permutation"]).map(str::to_owned),
        chance: number(&p["probability"]) as f32,
        path,
        hurt,
    }
}

impl Plan {
    pub fn read(doc: &TagDoc, hlmt: TagId, look: Option<usize>) -> Result<Self, String> {
        Ok(Self::from_fields(
            &tag_api::read_tag(doc, hlmt)?["fields"],
            look,
        ))
    }

    /// The plan of a `hlmt`'s fields, as `tag.read` gives them.
    pub(super) fn from_fields(fields: &Value, look: Option<usize>) -> Self {
        let materials = rows(&fields["materials"]);
        let mut out = Self {
            look,
            materials: materials
                .iter()
                .map(|m| text(&m["material_name"]).to_owned())
                .collect(),
            ..Self::default()
        };
        if let Some(d) = rows(&fields["new_damage_info"]).first() {
            let n = |k: &str| number(&d[k]) as f32;
            out.known = true;
            out.health = n("maximum_vitality");
            out.shield = n("maximum_shield_vitality");
            out.mends_after = n("stun_time");
            out.all_back_in = n("recharge_time");
            out.flags = words(&d["flags"]);
            out.sections = rows(&d["damage_sections"])
                .iter()
                .enumerate()
                .map(|(i, s)| Section {
                    index: i,
                    name: named(&s["name"]).map_or_else(|| format!("section {i}"), str::to_owned),
                    share: number(&s["vitality_percentage"]) as f32,
                    flags: words(&s["flags"]),
                    mends_after: number(&s["stun_time"]) as f32,
                    all_back_in: number(&s["recharge_time"]) as f32,
                    hit_by: materials
                        .iter()
                        .filter(|m| m["damage_section"].as_i64() == Some(i as i64))
                        .map(|m| text(&m["material_name"]).to_owned())
                        .collect(),
                    steps: rows(&s["instant_responses"])
                        .iter()
                        .enumerate()
                        .map(|(k, r)| Step::read(i, k, r))
                        .collect(),
                })
                .collect();
            out.elsewhere =
                usize::try_from(d["indirect_damage_section_index"].as_i64().unwrap_or(-1))
                    .ok()
                    .filter(|&i| i < out.sections.len());
            out.whole = out.sections.iter().position(|s| {
                s.hit_by.is_empty()
                    && Some(s.index) != out.elsewhere
                    && (s.has("takes_full_damage_when_object_dies")
                        || s.has("takes_full_damage_when_object_destroyed"))
            });
            out.seats = rows(&d["damage_seats"])
                .iter()
                .map(|s| {
                    (
                        text(&s["seat_label"]).to_owned(),
                        number(&s["direct_damage_scale"]) as f32,
                    )
                })
                .collect();
            for c in rows(&d["damage_constraints"]) {
                for k in ["damage_constraint_group_name", "damage_constraint_name"] {
                    if let Some(g) = named(&c[k]).filter(|g| !out.groups.iter().any(|x| x == g)) {
                        out.groups.push(g.to_owned());
                    }
                }
            }
        }
        out.read_parts(fields);
        out
    }

    /// The look's parts in its order, then the model's others.
    fn read_parts(&mut self, fields: &Value) {
        let regions = rows(&fields["regions"]);
        let looks = self
            .look
            .and_then(|i| rows(&fields["variants"]).get(i))
            .map_or(&[][..], |v| rows(&v["regions"]));
        let versions = |name: &str| {
            let r = regions.iter().find(|r| text(&r["name"]) == name);
            r.map_or_else(Vec::new, |r| {
                rows(&r["permutations"])
                    .iter()
                    .map(|p| text(&p["name"]).to_owned())
                    .collect()
            })
        };
        let mut order: Vec<String> = Vec::new();
        let all = looks
            .iter()
            .map(|r| &r["region"])
            .chain(regions.iter().map(|r| &r["name"]));
        for name in all.filter_map(named) {
            if !order.iter().any(|n| n == name) {
                order.push(name.to_owned());
            }
        }
        self.parts = order
            .into_iter()
            .map(|name| {
                let at = looks.iter().position(|r| text(&r["region"]) == name);
                let choices = at.map_or_else(Vec::new, |k| {
                    let path = format!(
                        "variants[{}].regions[{k}].permutations",
                        self.look.unwrap_or(0)
                    );
                    rows(&looks[k]["permutations"])
                        .iter()
                        .enumerate()
                        .map(|(i, p)| choice(p, format!("{path}[{i}]")))
                        .collect()
                });
                Part {
                    section: self.own_section(&name),
                    versions: versions(&name),
                    choices,
                    name,
                }
            })
            .collect();
    }

    /// The section most of `part`'s steps are in, the whole's aside; with
    /// no step, the one with its name.
    fn own_section(&self, part: &str) -> Option<usize> {
        let count = |s: &&Section| {
            s.steps
                .iter()
                .filter(|t| t.part.as_deref() == Some(part))
                .count()
        };
        let others = || self.sections.iter().filter(|s| Some(s.index) != self.whole);
        let most = others()
            .filter(|s| count(s) > 0)
            .fold(None, |best: Option<&Section>, s| match best {
                Some(b) if (count(&b), b.share) >= (count(&s), s.share) => Some(b),
                _ => Some(s),
            });
        most.or_else(|| others().find(|s| s.name == part))
            .map(|s| s.index)
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// The section a row's health is in: a part's own, or the whole's.
    pub fn section(&self, part: Option<&str>) -> Option<&Section> {
        let at = match part {
            None => self.whole,
            Some(p) => self.part(p)?.section,
        };
        self.sections.get(at?)
    }

    /// What `section` holds, in points.
    pub fn points(&self, section: &Section) -> f32 {
        self.health * section.share
    }

    /// The steps in one cell, the row's own section's first, then the
    /// whole's. What the whole does without a part is under Destroyed.
    pub fn steps(&self, part: Option<&str>, state: State) -> Vec<&Step> {
        let Some(name) = part else {
            let loose = self.section(None).map_or(&[][..], |s| &s.steps[..]);
            return if state == State::Destroyed {
                loose.iter().filter(|t| t.part.is_none()).collect()
            } else {
                Vec::new()
            };
        };
        let own = self.part(name).and_then(|p| p.section);
        let mut found: Vec<&Step> = self
            .sections
            .iter()
            .flat_map(|s| &s.steps)
            .filter(|t| t.part.as_deref() == Some(name) && t.state == state && state != State::New)
            .collect();
        found.sort_by_key(|t| (Some(t.section) != own, Some(t.section) != self.whole));
        found
    }

    /// The step a cell shows and edits.
    pub fn step(&self, part: Option<&str>, state: State) -> Option<&Step> {
        self.steps(part, state).into_iter().next()
    }

    /// What `part`'s section does that changes no part: joints that come
    /// loose, a seat that empties.
    pub fn loose(&self, part: &str) -> Vec<&Step> {
        self.section(Some(part)).map_or_else(Vec::new, |s| {
            s.steps.iter().filter(|t| t.part.is_none()).collect()
        })
    }

    /// When `step` comes, as its cell says it beside `part`'s version:
    /// `25%`, `with hull`, `with it all`, `1.5 s later`.
    pub fn when(&self, part: Option<&str>, step: &Step) -> String {
        let own = match part {
            Some(p) => self.part(p).and_then(|p| p.section),
            None => self.whole,
        };
        if Some(step.section) == own {
            format!("{}%", super::round(f64::from(step.left) * 100.0))
        } else if Some(step.section) == self.whole {
            "with it all".to_owned()
        } else {
            format!(
                "with {}",
                self.sections
                    .get(step.section)
                    .map_or("another part", |s| s.name.as_str())
            )
        }
    }

    /// The states of `part` whose steps come in the wrong order: a worse
    /// one while more is left.
    pub fn out_of_order(&self, part: &str) -> Vec<State> {
        let own = self.part(part).and_then(|p| p.section);
        let steps: Vec<&Step> = State::ALL
            .into_iter()
            .filter_map(|s| self.step(Some(part), s).filter(|t| Some(t.section) == own))
            .collect();
        steps
            .iter()
            .filter(|a| steps.iter().any(|b| disagree(a, b)))
            .map(|t| t.state)
            .collect()
    }
}

/// One of the two is worse and comes sooner.
fn disagree(a: &Step, b: &Step) -> bool {
    (a.state < b.state && a.left < b.left) || (b.state < a.state && b.left < a.left)
}

#[cfg(test)]
#[path = "plan_tests.rs"]
pub(crate) mod tests;
