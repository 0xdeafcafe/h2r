//! The Siege tool of the Map home (docs/apps/studio/game-setup.md, "Siege"):
//! the open map's Siege layout, phase by phase, saved as its map variant.
//!
//! A layout is the form of the built-in layouts and `h2 siege layout`
//! (`forge_doc::siege_layout`; docs/formats/rules/rules-engine-modes.md,
//! "Siege layouts"): labels on the map's own entries. Each site is a
//! territory flag numbered by the phase it is taken in; the goal (the final
//! stand) is a flag; each phase's spawn areas are starting locations
//! labelled `siege_attack` or `siege_defend` with the phase; a gate is a
//! solid object (`siege_barrier`) that stands open from its phase on. The
//! phases run 0 to `phases - 1` for the sites, and the final assault is
//! phase `phases`.
//!
//! **Plan from map** runs the layout recipe over the open map as edited
//! (`siege.layout`'s plan) and takes its result; every entry can then be
//! moved to another phase, added or taken out on the timeline. Save writes
//! `map-variants/<map>/siege.h2mapvariant` of the edit target, a labels-only
//! document siege.rules reads as it reads a built-in layout.
use forge_doc::BlockKind;
use forge_doc::siege_layout::{Barrier, Plan};
use serde_json::{Value, json};

use super::super::App;
use super::super::package_doc::Refusal;
use super::variant_doc::{self, BaseLabel, Parts};

pub const SITE: &str = "siege_site";
pub const GOAL: &str = "siege_goal";
pub const ATTACK: &str = "siege_attack";
pub const DEFEND: &str = "siege_defend";
pub const BARRIER: &str = "siege_barrier";
/// The most site phases a layout has (`siege.rules`' spawn labels number
/// up to 16).
pub const MAX_PHASES: i32 = 8;

/// Which side spawns at a start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Attack,
    Defend,
}

impl Side {
    pub fn of(word: &str) -> Option<Self> {
        match word {
            "attack" | ATTACK => Some(Self::Attack),
            "defend" | DEFEND => Some(Self::Defend),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Attack => "attack",
            Self::Defend => "defend",
        }
    }
}

/// A layout: the labels it puts on the map's entries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Territory flags and the phase each is a site of.
    pub sites: Vec<(u32, i32)>,
    /// The final stand's flag.
    pub goal: Option<u32>,
    /// Starting locations and the phase each side spawns there.
    pub attack: Vec<(u32, i32)>,
    pub defend: Vec<(u32, i32)>,
    pub barriers: Vec<Barrier>,
}

impl Layout {
    /// The site phases: one past the highest site's.
    pub fn phases(&self) -> i32 {
        self.sites.iter().map(|s| s.1 + 1).max().unwrap_or(0)
    }

    pub fn of_plan(plan: &Plan) -> Self {
        Self {
            sites: plan.sites.clone(),
            goal: Some(plan.goal),
            attack: plan.attack.clone(),
            defend: plan.defend.clone(),
            barriers: plan.barriers.clone(),
        }
    }

    /// The labels the variant writes, in the recipe's order.
    pub fn labels(&self) -> Vec<BaseLabel> {
        let mut out = Vec::new();
        let l = |block, index, text: &str, number| BaseLabel { block, index, label: text.to_owned(), number };
        for &(i, n) in &self.sites {
            out.push(l(BlockKind::NetgameFlags, i, SITE, Some(n)));
        }
        if let Some(g) = self.goal {
            out.push(l(BlockKind::NetgameFlags, g, GOAL, None));
        }
        for &(i, n) in &self.attack {
            out.push(l(BlockKind::StartingLocations, i, ATTACK, Some(n)));
        }
        for &(i, n) in &self.defend {
            out.push(l(BlockKind::StartingLocations, i, DEFEND, Some(n)));
        }
        for b in &self.barriers {
            out.push(l(b.block, b.index, BARRIER, Some(b.phase)));
        }
        out
    }

    /// A layout read back from its labels; labels of any other kind are
    /// left out.
    pub fn of_labels(labels: &[BaseLabel]) -> Self {
        let mut out = Self::default();
        for b in labels {
            let n = b.number.unwrap_or(0);
            match (b.label.as_str(), b.block) {
                (SITE, BlockKind::NetgameFlags) => out.sites.push((b.index, n)),
                (GOAL, BlockKind::NetgameFlags) => out.goal = Some(b.index),
                (ATTACK, BlockKind::StartingLocations) => out.attack.push((b.index, n)),
                (DEFEND, BlockKind::StartingLocations) => out.defend.push((b.index, n)),
                (BARRIER, block) if forge_doc::SOLID_BLOCKS.contains(&block) => {
                    out.barriers.push(Barrier { block, index: b.index, phase: n });
                }
                _ => {}
            }
        }
        out
    }

    /// Why the layout cannot be saved: no goal, no site, a phase with no
    /// site between the first and the last.
    pub fn refusal(&self) -> Option<String> {
        if self.sites.is_empty() {
            return Some("a Siege layout takes at least one site".into());
        }
        if self.goal.is_none() {
            return Some("a Siege layout needs its final stand: set the goal".into());
        }
        for p in 0..self.phases() {
            if !self.sites.iter().any(|s| s.1 == p) {
                return Some(format!("phase {p} has no site: each phase is taken at a site"));
            }
        }
        None
    }
}

/// The tool's state for the open map.
#[derive(Clone, Debug)]
pub struct SiegeTool {
    pub map: Option<String>,
    pub layout: Layout,
    pub saved: Option<Layout>,
    pub source: Option<(String, String)>,
    /// The timeline's phase: what the place rows label next.
    pub phase: i32,
    pub overlay: bool,
}

impl Default for SiegeTool {
    fn default() -> Self {
        Self { map: None, layout: Layout::default(), saved: None, source: None, phase: 0, overlay: true }
    }
}

/// An edit of the layout.
#[derive(Clone, Debug, PartialEq)]
pub enum SiegeEdit {
    /// The timeline's phase.
    Phase(i32),
    /// Flag `flag` is a site of `phase`, or no site (`None`).
    Site { flag: u32, phase: Option<i32> },
    Goal(Option<u32>),
    /// Start `start` is `side`'s in `phase`, or neither side's (`None`).
    Start { start: u32, side: Side, phase: Option<i32> },
    /// A gate: the solid entry opens from `phase` on, or is no gate.
    Barrier { block: BlockKind, index: u32, phase: Option<i32> },
    /// The whole layout (Plan from map, a reset).
    Layout(Box<Layout>),
    Overlay(bool),
}

fn check_phase(n: i32) -> Result<(), String> {
    if !(0..=MAX_PHASES).contains(&n) {
        return Err(format!("a phase is 0 to {MAX_PHASES}, not {n}"));
    }
    Ok(())
}

impl SiegeTool {
    pub fn apply(&mut self, edit: SiegeEdit) -> Result<(), String> {
        let l = &mut self.layout;
        match edit {
            SiegeEdit::Phase(n) => {
                check_phase(n)?;
                self.phase = n;
            }
            SiegeEdit::Site { flag, phase } => {
                if let Some(n) = phase {
                    check_phase(n)?;
                    if n == MAX_PHASES {
                        return Err("the last phase is the final assault on the goal: a site is in an earlier one".into());
                    }
                }
                l.sites.retain(|s| s.0 != flag);
                if l.goal == Some(flag) && phase.is_some() {
                    l.goal = None;
                }
                if let Some(n) = phase {
                    l.sites.push((flag, n));
                    l.sites.sort_by_key(|s| (s.1, s.0));
                }
            }
            SiegeEdit::Goal(flag) => {
                if let Some(f) = flag {
                    l.sites.retain(|s| s.0 != f);
                }
                l.goal = flag;
            }
            SiegeEdit::Start { start, side, phase } => {
                if let Some(n) = phase {
                    check_phase(n)?;
                }
                // A start has one label: the other side's goes.
                l.attack.retain(|s| s.0 != start);
                l.defend.retain(|s| s.0 != start);
                if let Some(n) = phase {
                    let list = match side {
                        Side::Attack => &mut l.attack,
                        Side::Defend => &mut l.defend,
                    };
                    list.push((start, n));
                    list.sort_by_key(|s| (s.1, s.0));
                }
            }
            SiegeEdit::Barrier { block, index, phase } => {
                if !forge_doc::SOLID_BLOCKS.contains(&block) {
                    return Err(format!("a gate is scenery, a crate, a machine or a vehicle, not {}", block.name()));
                }
                if let Some(n) = phase {
                    check_phase(n)?;
                }
                l.barriers.retain(|b| (b.block, b.index) != (block, index));
                if let Some(phase) = phase {
                    l.barriers.push(Barrier { block, index, phase });
                    l.barriers.sort_by_key(|b| (b.phase, b.block.name(), b.index));
                }
            }
            SiegeEdit::Layout(layout) => *l = *layout,
            SiegeEdit::Overlay(on) => self.overlay = on,
        }
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.saved.as_ref().is_some_and(|s| *s != self.layout)
    }

    /// What the timeline shows: each phase with its sites, spawn areas and
    /// the gates that open in it, the final assault last.
    pub fn timeline(&self) -> Vec<Value> {
        let l = &self.layout;
        let last = l.phases();
        (0..=last)
            .map(|p| {
                let of = |list: &[(u32, i32)]| list.iter().filter(|s| s.1 == p).map(|s| s.0).collect::<Vec<_>>();
                json!({
                    "phase": p,
                    "final": p == last,
                    "sites": of(&l.sites),
                    "goal": if p == last { json!(l.goal) } else { Value::Null },
                    "attack": of(&l.attack),
                    "defend": of(&l.defend),
                    "gates": l.barriers.iter().filter(|b| b.phase == p).map(|b| json!({"block": b.block.name(), "index": b.index})).collect::<Vec<_>>(),
                })
            })
            .collect()
    }
}

impl App {
    /// The tool's state, made afresh for another map and read from the
    /// edit target's Siege variant of the map the first time.
    pub fn siege_tool(&mut self) -> &mut SiegeTool {
        let map = self.session.map_name().map(str::to_owned);
        if self.game_setup.siege.map != map {
            self.game_setup.siege = SiegeTool { map: map.clone(), ..SiegeTool::default() };
            if let (Some(map), Some(target)) = (map, self.edit_target()) {
                let rel = variant_doc::source_of(&map, "siege");
                if let Ok(Some(doc)) = variant_doc::open(self, &target, &rel) {
                    let parts = variant_doc::read(&doc);
                    let t = &mut self.game_setup.siege;
                    t.layout = Layout::of_labels(&parts.labels);
                    t.source = Some((target, rel));
                }
            }
            let t = &mut self.game_setup.siege;
            t.saved = Some(t.layout.clone());
        }
        &mut self.game_setup.siege
    }

    /// Plan from map: the layout recipe over the open map as edited.
    pub fn siege_plan(&mut self, recipe: &forge_doc::siege_layout::Recipe) -> Result<(), String> {
        let scenario = self.session.scenario().ok_or("no map is open")?;
        let map = crate::api::siege_map_of(scenario)?;
        let plan = forge_doc::siege_layout::plan(&map, recipe)?;
        self.siege_tool().apply(SiegeEdit::Layout(Box::new(Layout::of_plan(&plan))))
    }

    /// Where an entry the layout names stands, for the overlay.
    pub fn siege_position(&self, block: BlockKind, index: u32) -> Option<[f32; 3]> {
        let s = self.session.scenario()?;
        s.get(block, index as usize, "position").ok()?.as_vec3()
    }

    /// Save the layout as the open map's Siege variant in `package`.
    pub fn siege_save(&mut self, package: &str) -> Result<String, Refusal> {
        let map = self.session.map_name().ok_or_else(|| Refusal::Refused("no map is open".into()))?.to_owned();
        let layout = self.siege_tool().layout.clone();
        if let Some(why) = layout.refusal() {
            return Err(Refusal::Refused(why));
        }
        let counts = |kind: BlockKind| self.session.scenario().map_or(0, |s| s.block(kind).len() as u32);
        for b in layout.labels() {
            if b.index >= counts(b.block) {
                return Err(Refusal::Refused(format!("{} {} names {} {}, which the map does not have", b.label, b.index, b.block.name(), b.index)));
            }
        }
        let sha = variant_doc::base_hash(self).map_err(Refusal::Failed)?;
        let parts = Parts { labels: layout.labels(), ..Parts::default() };
        let title = variant_doc::title("Siege", &map);
        let doc = variant_doc::compose(&map, sha, &title, "Laid out in Studio's Siege tool.", &parts).map_err(Refusal::Refused)?;
        let rel = variant_doc::source_of(&map, "siege");
        variant_doc::save(self, package, &rel, &doc)?;
        let t = &mut self.game_setup.siege;
        t.saved = Some(layout);
        t.source = Some((package.to_owned(), rel.clone()));
        Ok(rel)
    }

    /// What `siege.status` answers.
    pub fn siege_json(&mut self) -> Value {
        let t = self.siege_tool().clone();
        let at = |block, index| self.siege_position(block, index);
        let l = &t.layout;
        let flags = BlockKind::NetgameFlags;
        let starts = BlockKind::StartingLocations;
        json!({
            "map": t.map,
            "dirty": t.dirty(),
            "source": t.source.as_ref().map(|(p, r)| json!({"package": p, "path": r})),
            "phases": l.phases(),
            "phase": t.phase,
            "sites": l.sites.iter().map(|&(i, n)| json!({"flag": i, "phase": n, "position": at(flags, i)})).collect::<Vec<_>>(),
            "goal": l.goal.map(|g| json!({"flag": g, "position": at(flags, g)})),
            "attack": l.attack.iter().map(|&(i, n)| json!({"start": i, "phase": n, "position": at(starts, i)})).collect::<Vec<_>>(),
            "defend": l.defend.iter().map(|&(i, n)| json!({"start": i, "phase": n, "position": at(starts, i)})).collect::<Vec<_>>(),
            "gates": l.barriers.iter().map(|b| json!({"block": b.block.name(), "index": b.index, "phase": b.phase, "position": at(b.block, b.index)})).collect::<Vec<_>>(),
            "timeline": t.timeline(),
            "refusal": l.refusal(),
            "overlay": t.overlay,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_is_edited_phase_by_phase_and_reads_back_from_its_labels() {
        let mut t = SiegeTool::default();
        t.apply(SiegeEdit::Site { flag: 2, phase: Some(0) }).unwrap();
        t.apply(SiegeEdit::Site { flag: 3, phase: Some(1) }).unwrap();
        t.apply(SiegeEdit::Goal(Some(1))).unwrap();
        t.apply(SiegeEdit::Start { start: 0, side: Side::Attack, phase: Some(0) }).unwrap();
        t.apply(SiegeEdit::Start { start: 4, side: Side::Defend, phase: Some(2) }).unwrap();
        t.apply(SiegeEdit::Barrier { block: BlockKind::Crates, index: 22, phase: Some(2) }).unwrap();
        assert_eq!(t.layout.phases(), 2);
        assert_eq!(t.layout.refusal(), None);
        let timeline = t.timeline();
        assert_eq!(timeline.len(), 3, "two site phases and the final assault");
        assert_eq!(timeline[2]["goal"], json!(1));
        assert_eq!(timeline[2]["gates"][0]["index"], json!(22));
        let back = Layout::of_labels(&t.layout.labels());
        assert_eq!(back, t.layout);
        // A start moved to the other side loses its first label.
        t.apply(SiegeEdit::Start { start: 0, side: Side::Defend, phase: Some(1) }).unwrap();
        assert!(t.layout.attack.is_empty());
        // A site taken out leaves a gap the save refuses.
        t.apply(SiegeEdit::Site { flag: 2, phase: None }).unwrap();
        assert!(t.layout.refusal().unwrap().contains("phase 0"));
    }

    #[test]
    fn bad_edits_are_refused() {
        let mut t = SiegeTool::default();
        assert!(t.apply(SiegeEdit::Phase(-1)).is_err());
        assert!(t.apply(SiegeEdit::Site { flag: 0, phase: Some(MAX_PHASES) }).is_err());
        assert!(t.apply(SiegeEdit::Barrier { block: BlockKind::NetgameFlags, index: 0, phase: Some(1) }).is_err());
        assert_eq!(Layout::default().refusal().unwrap(), "a Siege layout takes at least one site");
        assert_eq!(Side::of("siege_attack"), Some(Side::Attack));
    }
}
