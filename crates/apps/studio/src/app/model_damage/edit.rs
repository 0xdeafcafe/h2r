//! Edits of a model's damage by part and state (`model.damage.set`, the
//! Model screen's Damage table). A list of them is one undo step.
//!
//! An edit says what the table says, "this wheel looks like `major` when a
//! quarter is left", and the rest follows here: the damage information, a
//! section for the part with the materials that are plainly its own, the
//! step in its place in the list, the part's number the game reads, and
//! the version in the look.

use map::TagId;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::hit::MOST;
use super::plan::{Part, Plan, State, Step, Warning};
use crate::app::App;
use crate::app::model_view::{self, Setup, block, set};
use crate::app::tag_doc::BlockOp;
use crate::app::tag_structure::{self, Command, Op};

/// The one record a damaged model has.
const INFO: &str = "new_damage_info[0]";
/// What a model without health is given when a part gets a step.
const HEALTH: f32 = 100.0;
/// A new section's share of the health, its pause and the time to mend,
/// where no other section says.
const SHARE: f32 = 0.2;
const MENDS: (f32, f32) = (2.0, 10.0);
/// Steps with a wait are among a section's first: the game keeps the one
/// that waits in three bits.
const WAITS: usize = 8;

/// A field that may be null: absent leaves it, null empties it.
fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

type Name = Option<Option<String>>;

/// What a part does in one state. What is not given stays.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StepEdit {
    /// None is the whole.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    /// The section it is in, or goes in: a name, or `whole` for a step that
    /// comes when all the health is gone. A part's own when not given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// How much is left when it comes, 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<f32>,
    /// The version it shows; null draws nothing.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub shows: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub keeps_playing: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub keeps_at: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub plays: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub at: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub hurts: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub hurts_at: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits: Option<f32>,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub waits_plays: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub waits_at: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<f32>,
    /// The tag's word for what may bring it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_by: Option<String>,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub throws_out: Name,
    /// The tag's word for what lets go, null for nothing.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub breaks: Name,
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub breaks_group: Name,
    /// The point whose fitted object is destroyed.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "Option::is_none")]
    pub breaks_off: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kills: Option<bool>,
    /// Every flag it has, by the tag's names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<Vec<String>>,
}

/// One edit of a model's damage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// The health and shield of the whole.
    Whole {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        health: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shield: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mends_after: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        all_back_in: Option<f32>,
    },
    /// A part's health, as a share or in points, and what hits it.
    Part {
        part: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        share: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        points: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mends_after: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        all_back_in: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hit_by: Option<Vec<String>>,
    },
    /// A step, made when there is none, and the version it shows.
    Step(StepEdit),
    /// Takes a step out. The look keeps its version.
    Remove {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        state: State,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section: Option<String>,
    },
    /// Puts a part's steps in order: the least damage first.
    Order { part: String },
    /// Gives every part the same share of the health.
    Even,
    /// A step for every version named for a state: `minor`, `medium`,
    /// `major`, `destroyed`. Of one part, or of all.
    Fill {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
    },
    /// How much of a hit on whoever sits there reaches them.
    Seat { seat: String, takes: f32 },
}

/// What an edit works on.
struct At<'a> {
    app: &'a mut App,
    hlmt: TagId,
    setup: &'a Setup,
    look: Option<usize>,
    every_look: bool,
}

fn within(what: &str, v: f32, most: f32) -> Result<f32, String> {
    if v.is_finite() && (0.0..=most).contains(&v) {
        Ok(v)
    } else if most == 1.0 {
        Err(format!("{what} is 0 to 1, not {v}"))
    } else {
        Err(format!("{what} can't be {v}"))
    }
}

fn percent(v: f32) -> String {
    format!("{}%", super::round(f64::from(v) * 100.0))
}

fn who(part: Option<&str>) -> &str {
    part.unwrap_or("the whole")
}

impl At<'_> {
    fn set(&mut self, path: &str, value: Value) -> Result<(), String> {
        set(self.app, self.hlmt, path, value)
    }

    fn plan(&self) -> Result<Plan, String> {
        Plan::read(&self.app.tags, self.hlmt, self.look)
    }

    fn known(&self, part: &str) -> Result<(), String> {
        if self.setup.hlmt_regions.iter().any(|r| r == part) {
            return Ok(());
        }
        Err(format!(
            "the model has no part {part:?} (it has {})",
            self.setup.hlmt_regions.join(", ")
        ))
    }

    /// The damage information, made when the model has none.
    fn info(&mut self, plan: &Plan, health: Option<f32>) -> Result<(), String> {
        if plan.known {
            return Ok(());
        }
        block(self.app, self.hlmt, "new_damage_info", BlockOp::Add)?;
        self.set(&format!("{INFO}.indirect_damage_section_index"), json!(-1))?;
        self.set(
            &format!("{INFO}.maximum_vitality"),
            json!(health.unwrap_or(HEALTH)),
        )
    }

    /// Adds a section and answers its number.
    fn add_section(&mut self, plan: &Plan, name: &str, share: f32) -> Result<usize, String> {
        self.info(plan, None)?;
        let i = plan.sections.len();
        block(
            self.app,
            self.hlmt,
            &format!("{INFO}.damage_sections"),
            BlockOp::Add,
        )?;
        let path = format!("{INFO}.damage_sections[{i}]");
        let like = plan
            .sections
            .iter()
            .find(|s| Some(s.index) != plan.whole && s.share > 0.0);
        let (after, back) = like.map_or(MENDS, |s| (s.mends_after, s.all_back_in));
        self.set(&format!("{path}.name"), json!(name))?;
        self.set(&format!("{path}.vitality_percentage"), json!(share))?;
        self.set(&format!("{path}.stun_time"), json!(after))?;
        self.set(&format!("{path}.recharge_time"), json!(back))?;
        self.set(
            &format!("{path}.resurrection_region_runtime_index"),
            json!(-1),
        )?;
        Ok(i)
    }

    /// The section that is `part`'s own, made when it has none, with the
    /// materials that carry its name and hit nothing else.
    fn own_section(&mut self, part: &str, done: &mut Vec<String>) -> Result<usize, String> {
        let plan = self.plan()?;
        if let Some(s) = plan.section(Some(part)) {
            return Ok(s.index);
        }
        self.known(part)?;
        let i = self.add_section(&plan, part, SHARE)?;
        let prefix = format!("{part}_");
        let taken = |m: &String| plan.sections.iter().any(|s| s.hit_by.contains(m));
        let own: Vec<String> = plan
            .materials
            .iter()
            .filter(|m| (*m == part || m.starts_with(&prefix)) && !taken(m))
            .cloned()
            .collect();
        if own.is_empty() {
            done.push(format!(
                "{part} has {} of the health, but no material on it: say what it is hit by",
                percent(SHARE)
            ));
        } else {
            self.hit_by(i, &own, &plan.materials)?;
            done.push(format!(
                "{part} has {} of the health, hit by {}",
                percent(SHARE),
                own.join(", ")
            ));
        }
        Ok(i)
    }

    fn hit_by(
        &mut self,
        section: usize,
        wanted: &[String],
        materials: &[String],
    ) -> Result<(), String> {
        if let Some(m) = wanted.iter().find(|m| !materials.contains(m)) {
            return Err(format!(
                "the model has no material {m:?} (it has {})",
                materials.join(", ")
            ));
        }
        let was = self.plan()?;
        for (i, m) in materials.iter().enumerate() {
            let now = was
                .sections
                .get(section)
                .is_some_and(|s| s.hit_by.contains(m));
            if wanted.contains(m) != now {
                let to = if now { -1 } else { section as i64 };
                self.set(&format!("materials[{i}].damage_section"), json!(to))?;
            }
        }
        Ok(())
    }

    /// The section a new step goes in.
    fn section_for(&mut self, e: &StepEdit, done: &mut Vec<String>) -> Result<usize, String> {
        let plan = self.plan()?;
        match (e.section.as_deref(), e.part.as_deref()) {
            (Some("whole"), _) | (None, None) => match plan.whole {
                Some(i) => Ok(i),
                None => {
                    let i = self.add_section(&plan, "main", 1.0)?;
                    let path = format!("{INFO}.damage_sections[{i}].flags");
                    self.set(&path, json!(["takes_full_damage_when_object_dies"]))?;
                    Ok(i)
                }
            },
            (Some(name), _) => named_section(&plan, name),
            (None, Some(part)) => self.own_section(part, done),
        }
    }

    fn step(&mut self, e: &StepEdit, done: &mut Vec<String>) -> Result<(), String> {
        let part = e.part.as_deref();
        let state = e.state.unwrap_or(if part.is_some() {
            State::New
        } else {
            State::Destroyed
        });
        if let Some(p) = part {
            self.known(p)?;
        }
        let when = [e.left, e.waits, e.skip, e.needs]
            .iter()
            .any(Option::is_some)
            || [
                &e.plays,
                &e.at,
                &e.hurts,
                &e.hurts_at,
                &e.waits_plays,
                &e.waits_at,
            ]
            .into_iter()
            .any(Option::is_some)
            || [&e.throws_out, &e.breaks, &e.breaks_group, &e.breaks_off]
                .into_iter()
                .any(Option::is_some)
            || e.hit_by.is_some()
            || e.kills.is_some()
            || e.flags.is_some();
        let keeps = e.keeps_playing.is_some() || e.keeps_at.is_some();
        let looks = e.shows.is_some() || keeps;
        if part.is_some() && state == State::New {
            if when || keeps {
                return Err(format!(
                    "{} starts out new: only its version can be set there",
                    who(part)
                ));
            }
        } else {
            self.write_step(e, state, done)?;
        }
        match part {
            Some(p) => self.write_version(p, state, e, looks, done)?,
            None if looks => return Err("the whole has no versions: give the part".into()),
            None => {}
        }
        if done.is_empty() {
            done.push(format!("{}, {}", who(part), state.words()));
        }
        Ok(())
    }

    fn write_step(
        &mut self,
        e: &StepEdit,
        state: State,
        done: &mut Vec<String>,
    ) -> Result<(), String> {
        let part = e.part.as_deref();
        let plan = self.plan()?;
        let wanted = e.section.as_deref().map(|n| {
            if n == "whole" {
                Ok(plan.whole)
            } else {
                named_section(&plan, n).map(Some)
            }
        });
        let wanted = wanted.transpose()?;
        let has = plan
            .steps(part, state)
            .into_iter()
            .find(|t| wanted.is_none_or(|w| w == Some(t.section)))
            .cloned();
        let step = match has {
            Some(t) => t,
            None => {
                let section = self.section_for(e, done)?;
                let count = self
                    .plan()?
                    .sections
                    .get(section)
                    .map_or(0, |s| s.steps.len());
                if count >= MOST {
                    return Err(format!(
                        "{} has {count} steps, and the game counts no more",
                        who(part)
                    ));
                }
                block(
                    self.app,
                    self.hlmt,
                    &format!("{INFO}.damage_sections[{section}].instant_responses"),
                    BlockOp::Add,
                )?;
                let whole = self.plan()?.whole == Some(section);
                let left = if whole { 0.0 } else { state.usual() };
                let becomes = if part.is_some() { state } else { State::New };
                let made = Step {
                    section,
                    index: count,
                    state,
                    left,
                    part: e.part.clone(),
                    ..Step::default()
                };
                let path = made.path();
                let region = part.and_then(|p| self.setup.hlmt_regions.iter().position(|r| r == p));
                self.set(&format!("{path}.region"), json!(part.unwrap_or_default()))?;
                self.set(
                    &format!("{path}.runtime_region_index"),
                    json!(region.map_or(-1, |r| r as i64)),
                )?;
                self.set(&format!("{path}.new_state"), json!(becomes.id()))?;
                self.set(&format!("{path}.damage_threshold"), json!(left))?;
                let at = if whole {
                    "with it all".to_owned()
                } else {
                    format!("at {} left", percent(e.left.unwrap_or(left)))
                };
                done.push(format!("{} is {} {at}", who(part), state.words()));
                made
            }
        };
        let path = step.path();
        let mut n = |field: &str, v: Option<f32>, most: f32| match v {
            Some(v) => {
                within(field, v, most).and_then(|v| self.set(&format!("{path}.{field}"), json!(v)))
            }
            None => Ok(()),
        };
        n("damage_threshold", e.left, 1.0)?;
        n("response_delay", e.waits, 600.0)?;
        n("skip_fraction", e.skip, 1.0)?;
        n("total_damage_threshold", e.needs, 1000.0)?;
        for (field, v) in [
            ("transition_effect", &e.plays),
            ("transition_damage_effect", &e.hurts),
            ("delay_effect", &e.waits_plays),
        ] {
            if let Some(v) = v {
                self.set(&format!("{path}.{field}"), json!(v))?;
            }
        }
        for (field, v) in [
            ("effect_marker_name", &e.at),
            ("damage_effect_marker_name", &e.hurts_at),
            ("delay_effect_marker_name", &e.waits_at),
            ("ejecting_seat_label", &e.throws_out),
            ("constraint_group_name", &e.breaks_group),
            ("destroyed_child_object_marker_name", &e.breaks_off),
        ] {
            if let Some(v) = v {
                self.set(
                    &format!("{path}.{field}"),
                    json!(v.as_deref().unwrap_or_default()),
                )?;
            }
        }
        if let Some(v) = &e.breaks {
            self.set(
                &format!("{path}.constraint_damage_type"),
                json!(v.as_deref().unwrap_or("none")),
            )?;
        }
        if let Some(v) = &e.hit_by {
            self.set(&format!("{path}.response_type"), json!(v))?;
        }
        if e.flags.is_some() || e.kills.is_some() {
            let mut flags = e.flags.clone().unwrap_or_else(|| step.flags.clone());
            if let Some(kills) = e.kills {
                flags.retain(|f| f != "kills_object");
                if kills {
                    flags.push("kills_object".into());
                }
            }
            self.set(&format!("{path}.flags"), json!(flags))?;
        }
        self.in_order(step.section)
    }

    /// The version `part` shows in `state`, in the look or in every look.
    /// A step that has none yet takes the version named for its state.
    fn write_version(
        &mut self,
        part: &str,
        state: State,
        e: &StepEdit,
        asked: bool,
        done: &mut Vec<String>,
    ) -> Result<(), String> {
        let looks: Vec<usize> = if self.every_look {
            (0..self.setup.variants.len()).collect()
        } else {
            self.look.into_iter().collect()
        };
        if looks.is_empty() && asked {
            return Err("the model has no look to show it in: make one first".into());
        }
        let picked = self
            .setup
            .regions
            .iter()
            .find(|r| r.name == part)
            .and_then(|r| r.variant.clone());
        for look in looks {
            let plan = Plan::read(&self.app.tags, self.hlmt, Some(look))?;
            let Some(p) = plan.part(part) else { continue };
            let shown = if Some(look) == self.look {
                picked.as_deref()
            } else {
                None
            };
            let has = p.version(shown, state).cloned();
            let guess = if has.is_none() && state != State::New {
                p.named_for(state).map(|v| Some(v.to_owned()))
            } else {
                None
            };
            let shows = e.shows.clone().or(guess);
            if shows.is_none() && !asked {
                continue;
            }
            let mut notes = Vec::new();
            let (r, vr) = model_view::variant_region(
                self.app,
                self.hlmt,
                look,
                &self.setup.hlmt_regions,
                part,
                &mut notes,
            )?
            .ok_or_else(|| notes.join("; "))?;
            let list = format!("variants[{look}].regions[{vr}].permutations");
            let choice = match p.choice(shown) {
                Some(c) => c.path.clone(),
                None => {
                    block(self.app, self.hlmt, &list, BlockOp::Add)?;
                    let path = format!("{list}[0]");
                    model_view::name_choice(
                        self.app,
                        self.hlmt,
                        &path,
                        r,
                        p.versions.first().map(String::as_str),
                    )?;
                    self.set(&format!("{path}.probability"), json!(1.0))?;
                    path
                }
            };
            if state == State::New {
                if let Some(v) = &shows {
                    model_view::name_choice(self.app, self.hlmt, &choice, r, v.as_deref())?;
                    let name = &self.setup.variants[look].name;
                    done.push(format!(
                        "{part} is {} in {name}",
                        v.as_deref().unwrap_or("left off")
                    ));
                }
                continue;
            }
            let at = match &has {
                Some(v) => v.path.clone(),
                None => self.add_version(&choice, state)?,
            };
            if let Some(v) = &shows {
                self.name_version(&at, r, v.as_deref())?;
            } else if has.is_none() {
                self.name_version(&at, r, p.choice(shown).and_then(|c| c.shows.as_deref()))?;
            }
            if let Some(v) = &e.keeps_playing {
                self.set(&format!("{at}.looping_effect"), json!(v))?;
            }
            if let Some(v) = &e.keeps_at {
                self.set(
                    &format!("{at}.looping_effect_marker_name"),
                    json!(v.as_deref().unwrap_or_default()),
                )?;
            }
            if let Some(v) = shows {
                let name = &self.setup.variants[look].name;
                done.push(format!(
                    "{part} shows {} there in {name}",
                    v.as_deref().unwrap_or("nothing")
                ));
            }
        }
        Ok(())
    }

    /// A state for the choice at `choice`, and its path.
    fn add_version(&mut self, choice: &str, state: State) -> Result<String, String> {
        let list = format!("{choice}.states");
        let count = tag_structure::list(&self.app.tags, self.hlmt, &list)?.count;
        block(self.app, self.hlmt, &list, BlockOp::Add)?;
        let at = format!("{list}[{count}]");
        self.set(&format!("{at}.state"), json!(state.id()))?;
        Ok(at)
    }

    /// Names a state's version, and its place in the part, which is what
    /// the game draws by.
    fn name_version(&mut self, at: &str, region: usize, shows: Option<&str>) -> Result<(), String> {
        let part = &self.setup.hlmt_regions[region];
        let place = match shows {
            None => -1,
            Some(name) => {
                let plan = self.plan()?;
                let versions = plan.part(part).map_or(&[][..], |p| &p.versions);
                let at = versions
                    .iter()
                    .position(|v| v == name)
                    .and_then(|i| i8::try_from(i).ok());
                at.map(i64::from).ok_or_else(|| {
                    format!(
                        "{part} has no version {name:?} (it has {})",
                        versions.join(", ")
                    )
                })?
            }
        };
        self.set(
            &format!("{at}.permutation_name"),
            json!(shows.unwrap_or_default()),
        )?;
        self.set(
            &format!("{at}.runtime_model_permutation_index"),
            json!(place),
        )
    }

    /// Puts a section's steps the way the game takes them, the most left
    /// first; ones at the same place keep their order.
    fn in_order(&mut self, section: usize) -> Result<(), String> {
        let plan = self.plan()?;
        let Some(s) = plan.sections.get(section) else {
            return Ok(());
        };
        let mut order: Vec<u32> = (0..s.steps.len() as u32).collect();
        order.sort_by(|&a, &b| {
            s.steps[b as usize]
                .left
                .total_cmp(&s.steps[a as usize].left)
        });
        if let Some(at) = order
            .iter()
            .position(|&i| s.steps[i as usize].waits > 0.0)
            .filter(|&at| at >= WAITS)
        {
            let t = &s.steps[order[at] as usize];
            return Err(format!(
                "{} can't wait: only the first {WAITS} steps of {} can, and it is number {}",
                who(t.part.as_deref()),
                s.name,
                at + 1
            ));
        }
        if order.iter().copied().eq(0..s.steps.len() as u32) {
            return Ok(());
        }
        let path = format!("{INFO}.damage_sections[{section}].instant_responses");
        tag_structure::run(
            &mut self.app.tags,
            &Command {
                tag: self.hlmt,
                path,
                op: Op::Move(order),
            },
        )
        .map(|_| ())
    }

    fn apply(&mut self, edit: &Edit) -> Result<String, String> {
        let mut done = Vec::new();
        match edit {
            Edit::Whole {
                health,
                shield,
                mends_after,
                all_back_in,
            } => {
                let plan = self.plan()?;
                self.info(&plan, *health)?;
                for (what, field, v) in [
                    ("health", "maximum_vitality", health),
                    ("shield", "maximum_shield_vitality", shield),
                    ("mends after", "stun_time", mends_after),
                    ("all back in", "recharge_time", all_back_in),
                ] {
                    if let Some(v) = v {
                        let v = within(what, *v, f32::MAX)?;
                        self.set(&format!("{INFO}.{field}"), json!(v))?;
                        done.push(format!("{what} {v}"));
                    }
                }
            }
            Edit::Part {
                part,
                share,
                points,
                mends_after,
                all_back_in,
                hit_by,
            } => {
                let i = self.own_section(part, &mut done)?;
                let plan = self.plan()?;
                let path = format!("{INFO}.damage_sections[{i}]");
                let share = match (share, points) {
                    (Some(_), Some(_)) => return Err("give share or points, not both".into()),
                    (Some(s), None) => Some(within("a share", *s, 1.0)?),
                    (None, Some(p)) if plan.health > 0.0 => {
                        Some(within("points", *p, plan.health)? / plan.health)
                    }
                    (None, Some(_)) => {
                        return Err(
                            "the model has no health to give a part of: set the whole's first"
                                .into(),
                        );
                    }
                    (None, None) => None,
                };
                if let Some(s) = share {
                    self.set(&format!("{path}.vitality_percentage"), json!(s))?;
                    done.push(format!(
                        "{part} has {} of the health, {} points",
                        percent(s),
                        super::round(f64::from(s * plan.health))
                    ));
                }
                for (what, field, v) in [
                    ("mends after", "stun_time", mends_after),
                    ("all back in", "recharge_time", all_back_in),
                ] {
                    if let Some(v) = v {
                        self.set(&format!("{path}.{field}"), json!(within(what, *v, 3600.0)?))?;
                        done.push(format!("{part} {what} {v} s"));
                    }
                }
                if let Some(m) = hit_by {
                    self.hit_by(i, m, &plan.materials)?;
                    done.push(format!(
                        "{part} is hit by {}",
                        if m.is_empty() {
                            "nothing".to_owned()
                        } else {
                            m.join(", ")
                        }
                    ));
                }
            }
            Edit::Step(e) => self.step(e, &mut done)?,
            Edit::Remove {
                part,
                state,
                section,
            } => {
                let plan = self.plan()?;
                let part = part.as_deref();
                let wanted = section.as_deref().map(|n| {
                    if n == "whole" {
                        Ok(plan.whole)
                    } else {
                        named_section(&plan, n).map(Some)
                    }
                });
                let wanted = wanted.transpose()?;
                let step = plan
                    .steps(part, *state)
                    .into_iter()
                    .find(|t| wanted.is_none_or(|w| w == Some(t.section)));
                let step =
                    step.ok_or_else(|| format!("{} has no step for {}", who(part), state.words()))?;
                let list = format!("{INFO}.damage_sections[{}].instant_responses", step.section);
                block(
                    self.app,
                    self.hlmt,
                    &list,
                    BlockOp::Remove(step.index as u32),
                )?;
                done.push(format!(
                    "{} no longer changes to {}",
                    who(part),
                    state.words()
                ));
            }
            Edit::Order { part } => {
                let plan = self.plan()?;
                let section = plan
                    .section(Some(part))
                    .ok_or_else(|| format!("{part} has no steps"))?;
                let mut steps: Vec<&Step> = section
                    .steps
                    .iter()
                    .filter(|t| t.part.as_deref() == Some(part))
                    .collect();
                steps.sort_by_key(|t| t.state);
                let mut left: Vec<f32> = steps.iter().map(|t| t.left).collect();
                left.sort_by(|a, b| b.total_cmp(a));
                for (t, left) in steps.iter().zip(&left).filter(|(t, l)| t.left != **l) {
                    self.set(&format!("{}.damage_threshold", t.path()), json!(left))?;
                }
                self.in_order(section.index)?;
                done.push(format!("{part} looks worse the less is left"));
            }
            Edit::Even => {
                let plan = self.plan()?;
                let mut sections: Vec<usize> =
                    plan.parts.iter().filter_map(|p| p.section).collect();
                sections.sort_unstable();
                sections.dedup();
                if sections.is_empty() {
                    return Err("no part has health of its own yet".into());
                }
                let share = (1000.0 / sections.len() as f32).floor() / 1000.0;
                for i in &sections {
                    self.set(
                        &format!("{INFO}.damage_sections[{i}].vitality_percentage"),
                        json!(share),
                    )?;
                }
                done.push(format!(
                    "{} parts have {} of the health each",
                    sections.len(),
                    percent(share)
                ));
            }
            Edit::Fill { part } => self.fill(part.as_deref(), &mut done)?,
            Edit::Seat { seat, takes } => {
                let plan = self.plan()?;
                let takes = within("what a seat takes", *takes, 100.0)?;
                self.info(&plan, None)?;
                let list = format!("{INFO}.damage_seats");
                let i = match plan.seats.iter().position(|(s, _)| s == seat) {
                    Some(i) => i,
                    None => {
                        block(self.app, self.hlmt, &list, BlockOp::Add)?;
                        self.set(
                            &format!("{list}[{}].seat_label", plan.seats.len()),
                            json!(seat),
                        )?;
                        plan.seats.len()
                    }
                };
                self.set(&format!("{list}[{i}].direct_damage_scale"), json!(takes))?;
                done.push(format!(
                    "whoever is in {seat} takes {} of a hit",
                    percent(takes)
                ));
            }
        }
        if done.is_empty() {
            return Err("the edit says nothing to change".into());
        }
        Ok(done.join("; "))
    }

    /// A step for each of `part`'s versions, or of every part's, that is
    /// named for a state and that nothing shows yet.
    fn fill(&mut self, part: Option<&str>, done: &mut Vec<String>) -> Result<(), String> {
        if let Some(p) = part {
            self.known(p)?;
        }
        let plan = self.plan()?;
        for e in plan
            .parts
            .iter()
            .filter(|p| part.is_none_or(|n| n == p.name))
            .flat_map(|p| to_fill(&plan, p))
        {
            self.step(&e, done)?;
        }
        if done.is_empty() {
            return Err(format!(
                "every version of {} that is called minor, medium, major or destroyed has its step",
                part.unwrap_or("the model's parts")
            ));
        }
        // The first sections of a model share it out between them.
        if plan.sections.is_empty() {
            done.push(self.apply(&Edit::Even)?);
        }
        Ok(())
    }
}

/// The steps [`Edit::Fill`] makes for `part`.
fn to_fill(plan: &Plan, part: &super::plan::Part) -> Vec<StepEdit> {
    State::ALL
        .into_iter()
        .skip(1)
        .filter_map(|s| Some((s, part.named_for(s)?)))
        .filter(|&(s, _)| plan.step(Some(&part.name), s).is_none())
        .map(|(state, v)| StepEdit {
            part: Some(part.name.clone()),
            state: Some(state),
            shows: Some(Some(v.to_owned())),
            ..StepEdit::default()
        })
        .collect()
}

fn named_section(plan: &Plan, name: &str) -> Result<usize, String> {
    let names = || {
        plan.sections
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let found = plan.sections.iter().find(|s| s.name == name);
    found.map(|s| s.index).ok_or_else(|| {
        format!(
            "no section is called {name:?} (there is whole, {})",
            names()
        )
    })
}

impl Plan {
    /// What the table marks, with the edits that put it right.
    pub fn warnings(&self) -> Vec<Warning> {
        let mut out = Vec::new();
        for p in &self.parts {
            let name = p.name.as_str();
            let wrong = self.out_of_order(name);
            if let [.., worse] = wrong[..] {
                let left = |s: State| self.step(Some(name), s).map_or(0.0, |t| t.left);
                let less = wrong
                    .iter()
                    .copied()
                    .filter(|s| *s < worse)
                    .min_by(|a, b| left(*a).total_cmp(&left(*b)));
                out.push(Warning {
                    part: Some(name.to_owned()),
                    words: format!(
                        "{name} looks worse at {} than at {}. Drag a step to put it in order",
                        percent(left(worse)),
                        percent(less.map_or(0.0, left))
                    ),
                    states: wrong,
                    offer: Some((
                        "Swap them",
                        vec![Edit::Order {
                            part: name.to_owned(),
                        }],
                    )),
                });
            }
            for s in State::ALL.into_iter().skip(1) {
                let Some(t) = self.step(Some(name), s).filter(|_| !p.choices.is_empty()) else {
                    continue;
                };
                let bad = match p.version(None, s) {
                    None => format!("{name} has no version for {}", s.words()),
                    Some(v) => match &v.shows {
                        Some(shows) if !p.versions.contains(shows) => {
                            format!("{name} has no version {shows}")
                        }
                        _ => continue,
                    },
                };
                let section = self.sections.get(t.section).map(|s| s.name.clone());
                out.push(Warning {
                    part: Some(name.to_owned()),
                    states: vec![s],
                    words: bad,
                    offer: Some((
                        "Take the step out",
                        vec![Edit::Remove {
                            part: Some(name.to_owned()),
                            state: s,
                            section,
                        }],
                    )),
                });
            }
            let none = p
                .section
                .and_then(|i| self.sections.get(i))
                .is_some_and(|s| s.share <= 0.0);
            if none && self.health > 0.0 {
                out.push(Warning {
                    part: Some(name.to_owned()),
                    states: Vec::new(),
                    words: format!("{name} has no health of its own: nothing it does comes until the whole is gone"),
                    offer: Some(("Share it out evenly", vec![Edit::Even])),
                });
            }
            let more = to_fill(self, p);
            if !more.is_empty() {
                let names: Vec<&str> = more
                    .iter()
                    .filter_map(|e| e.shows.as_ref()?.as_deref())
                    .collect();
                out.push(Warning {
                    part: Some(name.to_owned()),
                    states: Vec::new(),
                    words: format!("{name} has a version no step shows: {}", names.join(", ")),
                    offer: Some((
                        "Show them",
                        vec![Edit::Fill {
                            part: Some(name.to_owned()),
                        }],
                    )),
                });
            }
        }
        out
    }
}

impl App {
    /// Edits the damage of `tag`'s model as one undo step: every edit or
    /// none. Versions go in `look` (the one shown when none is given), or
    /// with `every_look` in all of them. Answers what each did.
    pub fn model_damage_edit(
        &mut self,
        tag: TagId,
        look: Option<usize>,
        every_look: bool,
        edits: &[Edit],
    ) -> Result<Vec<String>, String> {
        if edits.is_empty() {
            return Err("no edit was given".into());
        }
        let setup = self.model_setup_saved(tag)?;
        let hlmt = self.writable_hlmt(&setup)?;
        let look = look.or(setup.variant);
        if let Some(v) = look.filter(|&v| v >= setup.variants.len()) {
            return Err(format!(
                "the model has {} looks, no {v}",
                setup.variants.len()
            ));
        }
        let worn = |app: &App| -> Vec<Vec<Part>> {
            let plan = |v| Plan::read(&app.tags, hlmt, Some(v)).map(|p| p.parts).unwrap_or_default();
            (0..setup.variants.len()).map(plan).collect()
        };
        let before = if every_look { Vec::new() } else { worn(self) };
        let mut done = Vec::new();
        self.tag_step(label(edits), |app| {
            for (i, edit) in edits.iter().enumerate() {
                let mut at = At {
                    app: &mut *app,
                    hlmt,
                    setup: &setup,
                    look,
                    every_look,
                };
                let said = at.apply(edit);
                done.push(said.map_err(|e| {
                    if edits.len() > 1 {
                        format!("edit {}: {e}", i + 1)
                    } else {
                        e
                    }
                })?);
            }
            Ok(())
        })?;
        // The disc keeps looks that are alike in one place, so a change to
        // one of them is a change to the others.
        let after = if every_look { Vec::new() } else { worn(self) };
        let along: Vec<&str> = changed_looks(&before, &after)
            .into_iter()
            .filter(|v| Some(*v) != look)
            .map(|v| setup.variants[v].name.as_str())
            .collect();
        if !along.is_empty() {
            let says = format!("Changed in {} too, which share this on the disc. Undo, then keep a copy of the look to change it alone", along.join(", "));
            self.info(says.clone());
            done.push(says);
        }
        Ok(done)
    }
}

/// The looks that draw something else than before.
fn changed_looks(before: &[Vec<Part>], after: &[Vec<Part>]) -> Vec<usize> {
    let same = |a: &[Part], b: &[Part]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.choices == b.choices);
    (0..before.len().min(after.len())).filter(|&v| !same(&before[v], &after[v])).collect()
}

/// The undo step's name.
fn label(edits: &[Edit]) -> String {
    let [one] = edits else {
        return format!("Damage: {} edits", edits.len());
    };
    match one {
        Edit::Whole { .. } => "Damage: the whole".into(),
        Edit::Part { part, .. } => format!("Damage: {part}"),
        Edit::Step(e) => {
            let state = e.state.unwrap_or(if e.part.is_some() {
                State::New
            } else {
                State::Destroyed
            });
            format!("Damage: {}, {}", who(e.part.as_deref()), state.words())
        }
        Edit::Remove { part, state, .. } => {
            format!("Damage: {} without {}", who(part.as_deref()), state.words())
        }
        Edit::Order { part } => format!("Damage: {part} in order"),
        Edit::Even => "Damage: shared out evenly".into(),
        Edit::Fill { part } => format!(
            "Damage: show {}'s versions",
            part.as_deref().unwrap_or("every part")
        ),
        Edit::Seat { seat, .. } => format!("Damage: {seat}"),
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
