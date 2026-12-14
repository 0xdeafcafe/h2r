//! Offline environment preference learning. Only solved destinations enter
//! the dataset. Design names select the split and identify results, never
//! the input vector. See docs/apps/studio/director.md, "Incursion API".

mod network;

use super::{Design, Kind, Layout, Place, Point};
use crate::director::site::Hull;
use network::Model;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const DEFAULTS: &str =
    include_str!("../../../../../../../content/incursion/environment-preferences.json");
const N: usize = 7;
type Vector = [f32; N];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Feature {
    ForkSpan,
    RoadBend,
    DeckOffset,
    WalkStretch,
    RimRelief,
    RimAsymmetry,
    Overhead,
}

// Fixed ranges keep the held-out family out of preprocessing too.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Normalization {
    order: [Feature; N],
    min: Vector,
    max: Vector,
}

const NORMALIZATION: Normalization = Normalization {
    order: [
        Feature::ForkSpan,
        Feature::RoadBend,
        Feature::DeckOffset,
        Feature::WalkStretch,
        Feature::RimRelief,
        Feature::RimAsymmetry,
        Feature::Overhead,
    ],
    min: [0., 0., 0., 1., 0., 0., 0.],
    max: [48., 48., 48., 4., 48., 48., 1.],
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preference {
    id: String,
    feature: Feature,
    target: f64,
    weight: f64,
}

#[derive(Serialize)]
pub(crate) struct Preferences(Vec<Preference>);

impl Preferences {
    pub(crate) fn parse(value: Option<&Value>) -> Result<Self, String> {
        let defaults;
        let data = match value {
            Some(v) => v,
            None => {
                defaults = serde_json::from_str(DEFAULTS)
                    .map_err(|e| format!("environment preferences: {e}"))?;
                &defaults
            }
        };
        if !data
            .as_array()
            .is_some_and(|a| (1..=32).contains(&a.len()) && a.iter().all(Value::is_object))
        {
            return Err("expected 1 to 32 environment preference objects".into());
        }
        let rows: Vec<Preference> = serde_json::from_value(data.clone())
            .map_err(|e| format!("environment preferences: {e}"))?;
        let mut ids = BTreeSet::new();
        for row in &rows {
            if !(1..=64).contains(&row.id.len())
                || !row
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                || !ids.insert(&row.id)
            {
                return Err("expected unique preference ids of 1–64 ASCII letters, digits, dot, underscore or dash".into());
            }
            if !(0.0..=1.0).contains(&row.target) || !(0. < row.weight && row.weight <= 10.) {
                return Err(format!(
                    "{} needs target in [0,1] and weight in (0,10]",
                    row.id
                ));
            }
        }
        Ok(Self(rows))
    }

    fn utility(&self, x: Vector) -> f64 {
        let mut sum = 0.;
        let mut total = 0.;
        for row in &self.0 {
            let i = NORMALIZATION
                .order
                .iter()
                .position(|&f| f == row.feature)
                .unwrap();
            sum += row.weight * (1. - (f64::from(x[i]) - row.target).abs());
            total += row.weight;
        }
        sum / total
    }
}

// Clip the upward ray against all convex half-spaces. Road clearance
// has already passed, so an intersection above eye level is overhead.
fn overhead(hull: &Hull, [x, y, z]: Point) -> bool {
    let (mut low, mut high) = (z + 1.6, f32::INFINITY);
    for &[a, b, c, d] in &hull.planes {
        let bound = d - a * x - b * y;
        if c > 0. {
            high = high.min(bound / c);
        } else if c < 0. {
            low = low.max(bound / c);
        } else if bound < 0. {
            return false;
        }
        if low > high {
            return false;
        }
    }
    true
}

fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn features(p: &Place) -> Result<Vector, String> {
    let mut span = 0f32;
    let mut bend = 0.;
    let mut last = p.entry[1];
    for (a, b) in p.waypoints.iter().zip(&p.alternative) {
        span = span.max((a[1] - b[1]).abs());
        bend += (a[1] - last).abs();
        last = a[1];
    }
    let offset = (p.deck[1] - p.yard[1]).abs();
    let walk: f32 = p.to_deck.windows(2).map(|w| distance(w[0], w[1])).sum();
    let stretch = walk / distance(p.yard, p.deck);

    // Sample the quantised surface at y = +/-80 wu, every four units
    // through the court. Exclude the common port and terminal transition.
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut difference = 0.;
    let mut samples = 0;
    let mut covered = 0;
    let mut beyond = 0;
    for &point in &p.waypoints {
        let x = point[0];
        if (-64.0..=64.0).contains(&(x - p.yard[0])) {
            let column = (x / 32.).floor() as i32;
            let height = |row| {
                let patch = p
                    .patches
                    .iter()
                    .find(|q| q.at == [column, row])
                    .ok_or("missing rim terrain")?;
                Ok::<_, String>(patch.z(((x - column as f32 * 32.) * 2.) as usize, 32))
            };
            let (a, b) = (height(-3)?, height(2)?);
            low = low.min(a).min(b);
            high = high.max(a).max(b);
            difference += (a - b).abs();
            samples += 1;
        }
        if x > p.yard[0] {
            beyond += 1;
            if p.instances
                .iter()
                .filter(|i| !p.gate.contains(&i.id))
                .flat_map(|i| &i.hulls)
                .any(|h| overhead(h, point))
            {
                covered += 1;
            }
        }
    }
    let raw = [
        span,
        bend,
        offset,
        stretch,
        high - low,
        difference / samples as f32,
        covered as f32 / beyond as f32,
    ];
    if !raw.iter().all(|v| v.is_finite()) {
        return Err("incomplete destination features".into());
    }
    let Normalization { min, max, .. } = NORMALIZATION;
    Ok(std::array::from_fn(|i| {
        ((raw[i] - min[i]) / (max[i] - min[i])).clamp(0., 1.)
    }))
}

pub(in crate::director::live) fn inspect(
    p: &Place,
    model: Option<&Value>,
) -> Result<Value, String> {
    let x = features(p)?;
    let score = model.map(Model::parse).transpose()?.map(|m| m.score(x));
    Ok(json!({"normalization":NORMALIZATION, "features":x, "score":score}))
}

#[derive(Clone)]
pub(super) struct Candidate {
    index: u32,
    design: Design,
    x: Vector,
}

impl Candidate {
    pub(super) fn new(layout: &Layout, p: &Place) -> Result<Self, String> {
        Ok(Self {
            index: layout.index,
            design: layout.design,
            x: features(p)?,
        })
    }

    fn held_out(&self) -> bool {
        self.design.kind == Kind::Landing
    }
}

pub(super) fn train(candidates: Vec<Candidate>, preferences: Preferences) -> Result<Value, String> {
    let targets: Vec<_> = candidates
        .iter()
        .map(|c| preferences.utility(c.x))
        .collect();
    let mut training = Vec::new();
    let mut held_out = Vec::new();
    let mut cross = Vec::new();
    // Keep the first occurrence in sweep order. The terminal court
    // ignores exit style, for example. An identical vector in another
    // slot or split is still a member of that slot or split.
    let mut unique: Vec<usize> = Vec::new();
    let mut overlaps = Vec::new();
    for (i, a) in candidates.iter().enumerate() {
        let same = |&j: &usize| candidates[j].index == a.index && candidates[j].x == a.x;
        if unique
            .iter()
            .any(|&j| same(&j) && candidates[j].held_out() == a.held_out())
        {
            continue;
        }
        if unique.iter().any(same) {
            overlaps.push(a.index);
        }
        for &j in &unique {
            let b = &candidates[j];
            if a.index != b.index {
                continue;
            }
            let delta = targets[i] - targets[j];
            if delta.abs() <= 1e-6 {
                continue;
            }
            let pairs = if a.held_out() != b.held_out() {
                &mut cross
            } else if a.held_out() {
                &mut held_out
            } else {
                &mut training
            };
            pairs.push(if delta > 0. { (a.x, b.x) } else { (b.x, a.x) });
        }
        unique.push(i);
    }
    if training.is_empty() || held_out.is_empty() {
        return Err("preferences give no comparable pairs in training or holdout".into());
    }
    let active = NORMALIZATION
        .order
        .map(|f| preferences.0.iter().any(|r| r.feature == f));
    let mut model = Model::new(active);
    let before = model.metrics(&training);
    model.fit(&mut training);
    let validation = model.metrics(&held_out);
    let cross_validation = model.metrics(&cross);
    let after = model.metrics(&training);
    let mut ranking: Vec<_> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (c.index, model.score(c.x), i))
        .collect();
    // Stable sweep order breaks ties. The teacher never breaks a tie.
    ranking.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)));
    let slots: Vec<_> = ranking.chunk_by(|a,b| a.0 == b.0).map(|slot| {
        let (index, _, winner) = slot[0];
        let best = slot.iter().map(|&(_,_,i)| targets[i]).fold(f64::NEG_INFINITY, f64::max);
        let count = |held: bool| unique.iter().filter(|&&i| {
            candidates[i].index == index && candidates[i].held_out() == held
        }).count();
        json!({"index":index, "winner_teacher":targets[winner], "best_teacher":best,
            "winner_regret":best-targets[winner], "train_unique":count(false),
            "held_out_unique":count(true), "overlap":overlaps.iter().filter(|&&s| s==index).count()})
    }).collect();
    let ranking: Vec<_> = ranking
        .into_iter()
        .map(|(index, score, i)| {
            let c = &candidates[i];
            json!({"index":index, "design":c.design, "features":c.x, "held_out":c.held_out(),
              "score":score, "teacher":targets[i]})
        })
        .collect();
    let held_count = candidates.iter().filter(|c| c.held_out()).count();
    let held_unique = unique.iter().filter(|&&i| candidates[i].held_out()).count();
    Ok(
        json!({"model":model, "preferences":preferences, "ranking":ranking,
        "seed":network::SEED, "epochs":network::EPOCHS,
        "metrics":{"train_candidates":candidates.len()-held_count, "held_out_candidates":held_count,
            "train_unique":unique.len()-held_unique, "held_out_unique":held_unique, "overlap":overlaps.len(),
            "held_out_kind":Kind::Landing, "initial_train":before, "train":after, "held_out":validation,
            "cross":cross_validation, "slots":slots}}),
    )
}

#[cfg(test)]
mod tests;
