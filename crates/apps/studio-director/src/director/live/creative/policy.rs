//! A local proposal model for unseen destinations. The solver still owns
//! feasibility. Neither the teacher nor a text model runs during inference.
//! Studio brief 723de5383bf16760cbc73f9bbee1a3da9fddffa8fc14a8e5fc9a11973fe9df8f
//! supplied article guidance only (no approved cards).

#[cfg(test)]
mod audit;
mod fit;

use super::super::{
    gate::{MenuOptions, Plan, Sequence, Zone},
    place::{Approach, Design, Environment, Exit, Kind, MAX_INDEX, Scale, Side},
};
use serde_json::{Value, json};
use std::sync::OnceLock;

// Six observations, eight outdoor latents, eight recent controls, three
// landscape frequencies, three recent tunnel controls and three tunnel latents.
type Input = [f32; 31];
// Eight shape logits, three landscape scores, side, approach, scale, exit,
// objective, three sequence scores and three tunnel logits.
type Output = [f32; 22];
const KINDS: [Kind; 3] = [Kind::Freight, Kind::Shore, Kind::Landing];
const SEQUENCES: [Sequence; 3] = [Sequence::Single, Sequence::Relay, Sequence::Either];

struct Stream(u64);

impl Stream {
    // SplitMix64. Draws are isolated by request, independent of call order.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn signed(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 8_388_608. - 1.
    }
}

fn context(signals: [f32; 6], history: &[Design]) -> Input {
    let mut x = [0.; 31];
    x[..6].copy_from_slice(&signals.map(|s| 2. * s - 1.));
    // Preserve a stronger imprint of the last place without dropping the
    // older ones. A legacy design has no measured shape to feed back.
    for design in history {
        for value in &mut x[14..28] {
            *value *= 0.45;
        }
        if let Some(shape) = design.shape {
            for (dst, byte) in x[14..22].iter_mut().zip(shape) {
                *dst += 0.55 * (f32::from(byte) / 127.5 - 1.);
            }
        }
        for (dst, kind) in x[22..25].iter_mut().zip(KINDS) {
            *dst += 0.55 * (if design.kind == kind { 1. } else { -0.5 });
        }
        if let Some(section) = design.section {
            for (dst, byte) in x[25..28].iter_mut().zip(section) {
                *dst += 0.55 * (f32::from(byte) / 127.5 - 1.);
            }
        }
    }
    x
}

fn vary(x: &mut Input, rng: &mut Stream) {
    x[6..14].fill_with(|| rng.signed());
    x[28..31].fill_with(|| rng.signed());
}

fn strongest(scores: &[f32]) -> usize {
    (1..scores.len()).fold(0, |best, i| if scores[i] > scores[best] { i } else { best })
}

fn shape(y: &Output) -> [u8; 8] {
    std::array::from_fn(|i| ((1. + y[i].tanh()) * 127.5).round() as u8)
}

fn section(y: &Output) -> [u8; 3] {
    std::array::from_fn(|i| ((1. + y[19 + i].tanh()) * 127.5).round() as u8)
}

// scripts/incursion/space/local fits upward collision within 16 wu on
// six multiplayer maps. Generated passages are outside that evaluation.
// This estimates neither navigability nor a player's preference for cover.
fn local_cover(mut rays: [f64; 2]) -> f64 {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Weights {
        hidden: [[f64; 3]; 6],
        readout: [f64; 7],
    }
    #[derive(serde::Deserialize)]
    struct Profile {
        schema: String,
        horizon_wu: f64,
        weights: Weights,
    }
    static PROFILE: OnceLock<Profile> = OnceLock::new();
    let profile = PROFILE.get_or_init(|| {
        let profile: Profile = serde_json::from_str(include_str!(
            "../../../../../../../content/incursion/local-cover.json"
        ))
        .expect("embedded local cover profile");
        assert_eq!(profile.schema, "incursion-local-cover-v1");
        assert_eq!(profile.horizon_wu, 16.);
        profile
    });
    rays.sort_by(f64::total_cmp);
    let horizon = profile.horizon_wu;
    let [near, far] = rays.map(|d| 2. * d.min(horizon).ln_1p() / horizon.ln_1p() - 1.);
    let w = &profile.weights;
    let mut z = w.readout[6];
    for (i, &[a, b, bias]) in w.hidden.iter().enumerate() {
        z += w.readout[i] * (a * near + b * far + bias).tanh();
    }
    1. / (1. + (-z).exp())
}

fn exit_logit(raw: f32, prior: Option<f64>) -> f32 {
    prior.map_or(raw, |p| raw + (0.2 * (p - 0.5)) as f32)
}

fn decode(y: &Output, slot: u32, prior: Option<f64>) -> Plan {
    let kind = KINDS[strongest(&y[8..11])];
    let objective = if y[15] > 0. { Zone::Deck } else { Zone::Yard };
    let exit = if exit_logit(y[14], prior) > 0. {
        Exit::Tunnel
    } else {
        Exit::Pass
    };
    Plan {
        design: Design {
            environment: (slot > 0).then(|| match kind {
                Kind::Freight => Environment::Gorge,
                // The existing cut control determines whether the tidal
                // channel closes behind the temple or leaves a land neck.
                Kind::Shore if y[5] < 0. => Environment::Seafront,
                Kind::Shore => Environment::Island,
                Kind::Landing => Environment::Ridge,
            }),
            shape: Some(shape(y)),
            kind,
            side: if y[11] > 0. { Side::North } else { Side::South },
            approach: if y[12] > 0. {
                Approach::Switchback
            } else {
                Approach::Split
            },
            scale: if y[13] > 0. {
                Scale::Wide
            } else {
                Scale::Compact
            },
            exit,
            section: (slot < MAX_INDEX && exit == Exit::Tunnel).then(|| section(y)),
            biome: None,
        },
        objective,
        sequence: SEQUENCES[strongest(&y[16..19])],
        // Required by the wire contract even in traversal. No arrivals.
        squad_size: 1,
        target: objective,
    }
}

// Compare all prior places on the axes the new slot actually builds.
// The terminal court omits the exit. Mirroring and kind alone earn no credit.
fn layout(d: &Design, slot: u32) -> (Option<(bool, u8)>, Approach, Option<Exit>) {
    let fork = d.shape.map(|s| (s[6] >= 128, (s[7] / 85).min(2)));
    (fork, d.approach, (slot != MAX_INDEX).then_some(d.exit))
}

fn novelty(d: &Design, history: &[Design], slot: u32) -> (usize, Option<f32>) {
    let key = layout(d, slot);
    let repeats = history
        .iter()
        .filter(|old| layout(old, slot) == key)
        .count();
    let nearest = history
        .iter()
        .filter_map(|old| {
            let (x, y) = (d.shape?, old.shape?);
            Some(
                x.iter()
                    .zip(y)
                    .map(|(&u, v)| f32::from(u.abs_diff(v)))
                    .sum::<f32>()
                    / (8. * 255.),
            )
        })
        .reduce(f32::min);
    (repeats, nearest)
}

fn prefer(a: &(usize, Option<f32>), b: &(usize, Option<f32>)) -> std::cmp::Ordering {
    // Fewest repetitions wins outright. Continuous variation only breaks ties.
    b.0.cmp(&a.0)
        .then_with(|| a.1.unwrap_or_default().total_cmp(&b.1.unwrap_or_default()))
}

#[cfg(test)]
pub(in crate::director::live) fn propose(
    seed: u32,
    slot: u32,
    signals: [f32; 6],
    history: &[Design],
    attempt: u32,
) -> (Plan, Value) {
    propose_with_menu(
        seed,
        slot,
        signals,
        history,
        attempt,
        MenuOptions::default(),
        None,
    )
}

pub fn propose_with_menu(
    seed: u32,
    slot: u32,
    signals: [f32; 6],
    history: &[Design],
    attempt: u32,
    menu: MenuOptions,
    last_task: Option<Sequence>,
) -> (Plan, Value) {
    select(
        seed,
        slot,
        signals,
        history,
        attempt,
        menu,
        last_task,
        Strategy::Responsive,
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Strategy {
    #[cfg(test)]
    Novel,
    #[cfg(test)]
    Single,
    Responsive,
    #[cfg(test)]
    Light,
    #[cfg(test)]
    Formula,
}

// Tie-break on physical choices after enforcing the same repetition limit.
// No evidence adds exactly zero. Visits are independent of required walking.
fn affinity(plan: &Plan, [high, drive, walk, yard, deck, back]: [f32; 6]) -> f32 {
    let d = &plan.design;
    let Some(s) = d.shape else { return 0. };
    let axis = |value: u8| f32::from(value) / 127.5 - 1.;
    let side = |yes| if yes { 1. } else { -1. };
    let rim = side(d.approach == Approach::Switchback);
    let spread = side(d.scale == Scale::Wide);
    let link = side(s[6] >= 128);
    let goal = side(plan.objective == Zone::Deck);
    let road = (2. * high - 1.) * (rim + axis(s[3]) + axis(s[4]));
    let vehicle = (2. * drive - 1.) * (axis(s[0]) + spread);
    let explore = walk * (axis(s[1]) + link) + back * (link + axis(s[7]));
    let stay = (deck - yard) * (goal + rim + axis(s[4]));
    // The pier is the only drive onto a station. The ridge gives foot
    // explorers a long dogleg and the gorge rewards taking the low road.
    let route = match d.environment {
        Some(Environment::Island | Environment::Seafront) => 2. * drive - 1.,
        Some(Environment::Ridge) => walk + 0.5 * back,
        Some(Environment::Gorge) => 1. - 2. * high,
        None => 0.,
    };
    0.15 * (road + vehicle + explore + stay) + 0.45 * route
}

// Compare the previous outlet to the *entrance* being proposed, then
// score its own transition. A return favours seeing daylight farther
// round the bend. No exit score for a terminal, pass or reserve.
fn passage_response(d: &Design, history: &[Design], signals: [f32; 6]) -> f32 {
    let Some(last) = history.last() else {
        return 0.;
    };
    let [_, drive, walk, _, _, back] = signals;
    let wide = if d.scale == Scale::Wide { 1. } else { -1. };
    let arrival = match last.section {
        Some([projection, ..]) => 0.32 * wide * f32::from(projection) / 255.,
        None if last.exit == Exit::Pass => -0.18 * wide,
        None => 0.,
    };
    let Some([projection, position, width]) = d.section else {
        return arrival;
    };
    let squeeze = f32::from(projection.saturating_sub(128)) / 127.;
    let forward = f32::from(position) / 127.5 - 1.;
    let sky = f32::from(width) / 127.5 - 1.;
    let travel = 2. * drive - 1.;
    arrival
        + (0.25 * wide + 0.3 * walk - 0.25 * travel) * squeeze
        + 0.16 * back * forward
        + 0.12 * travel * sky
}

// The stores aisle and its bypass lower at opposite ends. Prefer an
// earlier stretch of cover on foot and a longer view on arrival by road.
// The opening has no stores. Its enclosed launch gives way to a longer
// view, while a terrace, beach or alpine start favours earlier cover.
fn stores_response(d: &Design, slot: u32, history: &[Design], signals: [f32; 6]) -> f32 {
    let (Some(shape), Some(last)) = (d.shape, history.last()) else {
        return 0.;
    };
    let Some(previous) = last.shape else {
        return 0.;
    };
    let timing = f32::from(shape[2]) / 127.5 - 1.;
    let [_, drive, explore, _, _, back] = signals;
    let travel = 2. * drive - 1.;
    let contrast = if slot == 1 {
        let enclosed = last.scale == Scale::Compact && last.exit == Exit::Tunnel;
        // Defer to measured travel once it is decisive.
        let direction = if enclosed { 1. } else { -1. };
        0.06 * direction * timing * (1. - travel.abs())
    } else {
        // A detour or return pays off with a differently placed opening.
        // Distance stays continuous across the mid-aisle threshold.
        let change = f32::from(shape[2].abs_diff(previous[2])) / 255.;
        (0.10 + 0.08 * explore.max(back)) * change
    };
    contrast + 0.12 * travel * timing
}

static FIT: OnceLock<fit::Policy> = OnceLock::new();

// At spawn travel is neutral and no objective has been visited. Reuse
// the learned shelter and span heads with a separate slot-zero stream.
pub fn opening(seed: u32, attempt: u32) -> (Design, Value) {
    let mut x = context([0.5, 0.5, 0.5, 0., 0., 0.], &[]);
    let mut rng = Stream((u64::from(seed) << 32) | u64::from(attempt));
    vary(&mut x, &mut rng);
    let scores = FIT.get_or_init(fit::train).predict(&x);
    let mut design = decode(&scores, 0, None).design;
    design.section = None;
    (design, json!({"seed":seed,"attempt":attempt,"head_scores":scores}))
}

#[allow(clippy::too_many_arguments)]
fn select(
    seed: u32,
    slot: u32,
    signals: [f32; 6],
    history: &[Design],
    attempt: u32,
    menu: MenuOptions,
    last_task: Option<Sequence>,
    strategy: Strategy,
) -> (Plan, Value) {
    let policy = FIT.get_or_init(fit::train);
    // At 0.6 wu over the centre line the common lower banks in
    // forerunner::passage sit at ±7.4 wu. Use their fixed cross-section
    // before choosing either roof, excluding any later tunnel ribs.
    let prior = (slot < MAX_INDEX).then(|| local_cover([7.4, 7.4]));
    let mut x = context(signals, history);
    let mut rng = Stream((u64::from(seed) << 32) | (u64::from(slot) << 8) | u64::from(attempt));
    // Fresh latent draws for solver retries. No slot number enters a head.
    // Keep one responsive whole proposal, never splice together heads
    // from different draws or force a cadence of open and covered spaces.
    let draws = match strategy {
        #[cfg(test)]
        Strategy::Single => 1,
        _ if history.is_empty() => 1,
        _ => 24,
    };
    // At sustained full drive or walk the scale head can saturate for
    // every latent draw. After two equal scales let half the candidates
    // explore with weaker travel evidence. Rank all against actual play.
    let repeated = matches!(history, [.., a, b] if a.scale == b.scale);
    let mut draw = |i| {
        let travel_weight = if strategy == Strategy::Responsive && repeated && i % 2 == 1 {
            0.25
        } else {
            1.0
        };
        for j in 1..=2 {
            x[j] = (2. * signals[j] - 1.) * travel_weight;
        }
        vary(&mut x, &mut rng);
        let y = match strategy {
            #[cfg(test)]
            Strategy::Formula => fit::supervise(&x),
            _ => policy.predict(&x),
        };
        let mut plan = decode(&y, slot, prior);
        // Rank what the player will see. A forced tunnel uses this same
        // draw's section even when its unconstrained exit was a pass.
        menu.apply(slot, &mut plan, Some(section(&y)));
        follow_route(&mut plan.design, &y, slot, history);
        menu.force_coast(slot, &mut plan.design, history);
        menu.force_biome(slot, &mut plan.design, history);
        part_from_seafront(&mut plan.design, history);
        (plan, y, travel_weight)
    };
    let score = |plan: Plan, y: Output, travel_weight: f32| {
        let rank = novelty(&plan.design, history, slot);
        let scale_bonus = if strategy == Strategy::Responsive {
            contrast(&plan.design, history)
        } else {
            0.
        };
        let repeat_cost = if strategy == Strategy::Responsive && last_task == Some(plan.sequence) {
            0.65
        } else {
            0.
        };
        let environment_cost = if strategy == Strategy::Responsive {
            repeated_environment(&plan.design, history)
        } else {
            0.
        };
        let preference = match strategy {
            Strategy::Responsive => {
                affinity(&plan, signals)
                    + passage_response(&plan.design, history, signals)
                    + stores_response(&plan.design, slot, history, signals)
            }
            #[cfg(test)]
            Strategy::Light => 0.3 * affinity(&plan, signals),
            #[cfg(test)]
            Strategy::Novel | Strategy::Single | Strategy::Formula => 0.,
        };
        (
            plan,
            y,
            rank,
            (
                rank.0,
                rank.1.map(|d| d + preference + scale_bonus - repeat_cost - environment_cost),
            ),
            preference,
            travel_weight,
        )
    };
    let (plan, scores, (repeats, distance), _, preference, travel_weight) = (0..draws)
        .map(&mut draw)
        // After a seafront every draw may also carry on out to the island,
        // ranked like any other candidate.
        .flat_map(|(plan, y, travel_weight)| {
            let island = coast(&plan.design, slot, history).map(|design| Plan {
                design,
                ..plan.clone()
            });
            std::iter::once(plan)
                .chain(island)
                .map(move |plan| (plan, y, travel_weight))
        })
        .map(|(plan, y, travel_weight)| score(plan, y, travel_weight))
        .max_by(|a, b| prefer(&a.3, &b.3))
        .unwrap();
    let receipt = json!({
        "schema":"incursion-proposal-v1", "seed":seed, "slot":slot, "attempt":attempt,
        "signals":signals, "history_len":history.len(), "draws":draws, "travel_weight":travel_weight,
        "ranking":format!("{strategy:?}"), "affinity":distance.map(|_| preference),
        "previous_task":last_task,
        "passage_response":if strategy == Strategy::Responsive { passage_response(&plan.design, history, signals) } else { 0. },
        "stores_response":if strategy == Strategy::Responsive { stores_response(&plan.design, slot, history, signals) } else { 0. },
        "scale_bonus":if strategy == Strategy::Responsive { contrast(&plan.design, history) } else { 0. },
        "environment_cost":if strategy == Strategy::Responsive { repeated_environment(&plan.design, history) } else { 0. },
        "layout_repeats":repeats, "nearest_separation":distance, "controls":plan.design.shape,
        "section":plan.design.section, "head_scores":scores, "metrics":policy.metrics,
        "cover_prior":prior, "effective_exit_logit":exit_logit(scores[14],prior),
    });
    (plan, receipt)
}

// The route rules. Every proposal obeys them, whatever the strategy:
// - an island is reached only from a seafront, so the leg before it is a
//   seafront, and a run raises at most one island (the mainland fills 240
//   of the 256 collision patches and one island may take all 16 that
//   remain, place::ISLAND_PATCHES_MAX);
// - no environment twice in a row;
// - the last leg differs from the first in environment or template.
// `history` holds the committed legs before `slot`, or only the opening
// for slot 1. The opening and legacy designs have no environment.
pub fn route_allows(d: &Design, slot: u32, history: &[Design]) -> bool {
    let Some(env) = d.environment else {
        return true;
    };
    let previous = history.last().and_then(|old| old.environment);
    if previous == Some(env) {
        return false;
    }
    if env == Environment::Island
        && (previous != Some(Environment::Seafront)
            || history.iter().any(|old| old.environment == Some(env)))
    {
        return false;
    }
    // Slot 1's history is the opening, so the first leg is history[0]
    // only once at least one leg has been committed.
    if slot == MAX_INDEX
        && history.len() + 1 == slot as usize
        && let Some(first) = history.first()
        && first.environment == Some(env)
        && template(first) == template(d)
    {
        return false;
    }
    true
}

/// The large layout choices that make two legs of one environment read as
/// the same place: the approach (split or switchback) and the scale.
pub fn template(d: &Design) -> (Approach, Scale) {
    (d.approach, d.scale)
}

// Constrained decode: when the draw's environment breaks a rule, take the
// strongest landscape head that may follow, keeping every other head of
// the same draw. A Shore head prefers its own cut and otherwise takes the
// other side of the same control: an island cut that may not raise an
// island becomes a seafront, and a seafront cut right after a seafront
// carries on out to the island. The shape is kept either way. Gorge and
// Ridge differ, so one of them always follows any environment, and with
// the seafront at least one also differs from the first leg.
fn follow_route(d: &mut Design, y: &Output, slot: u32, history: &[Design]) {
    if route_allows(d, slot, history) {
        return;
    }
    let mut kinds = [0, 1, 2];
    kinds.sort_by(|&a, &b| y[8 + b].total_cmp(&y[8 + a]));
    for k in kinds {
        let options: &[Environment] = match KINDS[k] {
            Kind::Freight => &[Environment::Gorge],
            Kind::Shore if y[5] < 0. => &[Environment::Seafront, Environment::Island],
            Kind::Shore => &[Environment::Island, Environment::Seafront],
            Kind::Landing => &[Environment::Ridge],
        };
        for &env in options {
            let next = Design {
                environment: Some(env),
                kind: KINDS[k],
                ..*d
            };
            if route_allows(&next, slot, history) {
                *d = next;
                return;
            }
        }
    }
    unreachable!("no environment may follow {history:?} at slot {slot}");
}

// The coastal continuation of a draw: right after a seafront, while the
// run has no island, the same layout out on the island.
fn coast(d: &Design, slot: u32, history: &[Design]) -> Option<Design> {
    let mut island = Design {
        environment: Some(Environment::Island),
        kind: Kind::Shore,
        ..*d
    };
    part_from_seafront(&mut island, history);
    (d.environment != island.environment
        && history.last().and_then(|old| old.environment) == Some(Environment::Seafront)
        && route_allows(&island, slot, history))
    .then_some(island)
}

// An island leg that keeps the seafront's template repeats its mainland
// yard: the fork, approach and structures stand where they stood one leg
// before (seed 4242, legs 2 and 3). Take the other approach instead.
fn part_from_seafront(d: &mut Design, history: &[Design]) {
    if d.environment == Some(Environment::Island)
        && let Some(last) = history.last()
        && last.environment == Some(Environment::Seafront)
        && template(last) == template(d)
    {
        d.approach = match d.approach {
            Approach::Split => Approach::Switchback,
            Approach::Switchback => Approach::Split,
        };
    }
}

// Discourage repeating the same walk, even with a different fork or
// roof. A strong preference can still win when the alternatives fit poorly.
fn repeated_environment(d: &Design, history: &[Design]) -> f32 {
    let Some(env) = d.environment else { return 0. };
    let mut cost = 0.;
    for (i, old) in history.iter().rev().enumerate() {
        if old.environment == Some(env) {
            cost += if i == 0 { 0.9 } else { 0.3 };
        }
    }
    cost
}

// Reward a release after a tight fork and compression after open ground.
// Sustained player behaviour can outweigh one repeat.
fn contrast(next: &Design, history: &[Design]) -> f32 {
    let Some(last) = history.last() else {
        return 0.;
    };
    if next.scale == last.scale {
        return 0.;
    }
    if history
        .iter()
        .rev()
        .take_while(|d| d.scale == last.scale)
        .count()
        >= 2
    {
        0.95
    } else {
        0.32
    }
}

#[cfg(test)]
mod tests;
