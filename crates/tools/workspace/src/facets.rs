//! Facets and the role ladder (docs/dev/cross-game-data.md).
//!
//! The catalogue ([`catalogue`]) is data, `facets.yaml` beside this file:
//! each facet's kind, the axis of a mix that owns it, and its fit. The
//! facets marked `ladder` are resolved here, at the level build, for each
//! object of the target sandbox that has them ([`subjects`]):
//!
//! | Rung | The object's facet comes from |
//! |---|---|
//! | 1 [`Rung::Own`] | itself: its sandbox is the axis's, or carries the facet for the axis's model (`homes`) |
//! | 5 [`Rung::Bound`] | itself: a bound facet is never copied |
//! | 2 [`Rung::Role`] | the axis's sandbox's object of the same role |
//! | 3 [`Rung::Alias`] | the axis's sandbox's object of the role's alias |
//! | `none` [`Rung::Absent`] | itself: the axis's sandbox says `none` for the role (no object to give it) |
//! | 4 [`Rung::Donor`] | the axis's sandbox's kind donor (`donors: { unit: player.multiplayer }`) |
//! | gap | nothing: a [`Gap`], an error naming object, facet and axis |
//!
//! A donor must itself be at home under the axis's model: an object the
//! axis's sandbox borrows (Halo 3's Elite over Halo 2's `elite_mp`) is not
//! its own role's donor, so it climbs to the kind donor. An Elite row
//! marked `hud: donor` carries no unit HUD. An Elite under a different HUD
//! axis can still take that sandbox's Elite HUD where available.
//!
//! [`crate::sandbox_source::SandboxSource`] writes each fill into the
//! build's copy of the tag; [`explain`] prints the same steps for a mix
//! (`h2 sandbox explain`).
use std::collections::BTreeSet;
use std::fmt;
use std::sync::OnceLock;

use serde::Deserialize;
use tags::repo::TagKey;

use crate::sandbox::{Game, Resolved, Row, Sandbox};

/// The catalogue's text.
pub const SOURCE: &str = include_str!("facets.yaml");

/// Whether a donor's value may be copied onto another object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Numbers and references that do not depend on the body.
    Portable,
    /// Tied to the object's own model, skeleton, shapes or animations.
    Bound,
}

/// One row of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facet {
    pub name: String,
    pub kind: String,
    pub axis: String,
    pub fit: Fit,
    /// Resolved by the ladder at the build ([`ladder`]).
    #[serde(default)]
    pub ladder: bool,
    /// A bound facet the build refits: its writer fits the donor's value
    /// to the object's own body (`vehicle.drive`: a donor's drive on the
    /// vehicle's own ground points), so it climbs the ladder as a portable
    /// one does, and a `none` row climbs on to the kind donor.
    #[serde(default)]
    pub refit: bool,
    pub holds: String,
}

/// The catalogue: its kinds, axes and facets, in file order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub kinds: Vec<String>,
    pub axes: Vec<String>,
    pub facets: Vec<Facet>,
}

/// Reads a catalogue: each facet's kind and axis are listed, its name is
/// `<kind>.<part>`, and no name is given twice.
pub fn parse(text: &str) -> Result<Catalogue, String> {
    let c: Catalogue = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    let mut seen = BTreeSet::new();
    for f in &c.facets {
        if !c.kinds.contains(&f.kind) {
            return Err(format!("{}: kind {:?} is not one of {}", f.name, f.kind, c.kinds.join(", ")));
        }
        if !c.axes.contains(&f.axis) {
            return Err(format!("{}: axis {:?} is not one of {}", f.name, f.axis, c.axes.join(", ")));
        }
        if !f.name.starts_with(&format!("{}.", f.kind)) {
            return Err(format!("{}: a facet's name starts with its kind, {:?}", f.name, f.kind));
        }
        if !seen.insert(f.name.as_str()) {
            return Err(format!("{}: named twice", f.name));
        }
    }
    Ok(c)
}

/// The catalogue the build uses (`facets.yaml`).
pub fn catalogue() -> &'static Catalogue {
    static C: OnceLock<Catalogue> = OnceLock::new();
    C.get_or_init(|| parse(SOURCE).unwrap_or_else(|e| panic!("facets.yaml: {e}")))
}

/// A facet of the catalogue, by name.
pub fn facet(name: &str) -> Option<&'static Facet> {
    catalogue().facets.iter().find(|f| f.name == name)
}

/// The model a sandbox runs an axis by: its `hud` for the hud axis, its
/// `rules` for gameplay, its `movement` for physics. The
/// other axes have none: an object there is at home only in its own sandbox.
pub fn model(s: &Sandbox, axis: &str) -> Option<Game> {
    match axis {
        "hud" => Some(s.hud),
        "gameplay" => Some(s.rules),
        "physics" => Some(s.movement),
        _ => None,
    }
}

/// The models `s`'s objects carry `facet` for: its `homes` row, else its
/// own model for the facet's axis.
pub fn homes(s: &Sandbox, facet: &Facet) -> Vec<Game> {
    match s.homes.get(&facet.name) {
        Some(h) => h.clone(),
        None => model(s, &facet.axis).into_iter().collect(),
    }
}

/// The sandbox an object belongs to: the one of the set whose non-empty
/// prefix starts its path (the longest), else `prefer` when it has no
/// prefix, else the set's first with no prefix (Halo 2's own tags), else
/// `prefer`: a set with no sandbox for unprefixed tags takes an object
/// only the sandbox naming it covers as that sandbox's.
pub fn owner<'a>(set: &'a Resolved, key: &TagKey, prefer: &'a Sandbox) -> &'a Sandbox {
    set.sources()
        .filter(|s| !s.prefix.is_empty() && key.path.starts_with(&s.prefix))
        .max_by_key(|s| s.prefix.len())
        .or_else(|| {
            set.sources()
                .find(|s| prefer.prefix.is_empty() && s.id == prefer.id)
        })
        .or_else(|| set.sources().find(|s| s.prefix.is_empty()))
        .unwrap_or(prefer)
}

/// The sandbox an axis of `target` takes its rows from: the axis's
/// sandbox for a mix, else `target` itself.
pub fn axis_sandbox<'a>(set: &'a Resolved, target: &'a Sandbox, axis: &str) -> &'a Sandbox {
    target
        .axes
        .as_ref()
        .and_then(|m| m.axes().into_iter().find(|(a, _)| *a == axis).map(|(_, id)| id.to_owned()))
        .and_then(|id| set.provider(&id))
        .unwrap_or(target)
}

/// The sandbox a facet of `target` is climbed in: the axis's sandbox, except
/// `vehicle.prompts`, whose string ids the shipped HUD globals' `unic` must
/// hold. Those globals are Halo 2's whatever HUD model the mix draws, so the
/// donor is a vehicle of a Halo 2-model sandbox (the axis's when it is one,
/// else the set's own-tag one), never Halo 3's or Halo 1's. The build takes
/// a donor's prompt only for a prompt whose own text it cannot carry into
/// that list (`sandbox_source::prompt_text`).
pub fn facet_sandbox<'a>(set: &'a Resolved, target: &'a Sandbox, facet: &Facet) -> &'a Sandbox {
    let axis = axis_sandbox(set, target, &facet.axis);
    if facet.name != "vehicle.prompts" || axis.hud.is_host() {
        return axis;
    }
    let mut h2 = set.sources().filter(|s| s.hud.is_host());
    let first = h2.next();
    first
        .into_iter()
        .chain(h2)
        .min_by_key(|s| !s.prefix.is_empty())
        .unwrap_or(axis)
}

/// Where an object's facet comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rung {
    /// 1: its own.
    Own,
    /// 2: the axis's sandbox's object of the same role.
    Role,
    /// 3: the axis's sandbox's object of the role's alias.
    Alias,
    /// 4: the axis's sandbox's kind donor.
    Donor,
    /// 5: bound, never copied: its own.
    Bound,
    /// The axis's sandbox has `none` for the role: its own.
    Absent,
}

impl Rung {
    /// What the report calls it.
    pub fn label(self) -> &'static str {
        match self {
            Rung::Own => "1 own",
            Rung::Role => "2 role",
            Rung::Alias => "3 alias",
            Rung::Donor => "4 donor",
            Rung::Bound => "5 bound",
            Rung::Absent => "none-row",
        }
    }

    /// Whether the build copies the donor's facet onto the object.
    pub fn fills(self) -> bool {
        matches!(self, Rung::Role | Rung::Alias | Rung::Donor)
    }
}

/// An object of the target with a ladder facet: the role it fills there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    pub object: TagKey,
    pub role: String,
    /// Its kind in the catalogue (`unit`, `weapon`, `vehicle`).
    pub kind: &'static str,
}

/// The objects of `target` the ladder runs for: the player units (the
/// Elite in a multiplayer build only, as it is only placed there) and
/// each weapon role's tag and precision tag, and each vehicle role's tag,
/// precision tag and `also` tags. An object in two roles is
/// listed once, by its first.
pub fn subjects(target: &Sandbox, multiplayer: bool) -> Vec<Subject> {
    let mut out: Vec<Subject> = Vec::new();
    let mut add = |object: &TagKey, role: &str, kind: &'static str| {
        if !out.iter().any(|s| s.object == *object) {
            out.push(Subject {
                object: object.clone(),
                role: role.to_owned(),
                kind,
            });
        }
    };
    add(&target.player_multiplayer, "player.multiplayer", "unit");
    add(&target.player_campaign, "player.campaign", "unit");
    if multiplayer && let Some(e) = &target.player_elite {
        add(&e.unit, "player.elite", "unit");
    }
    let weap = map::FourCC(*b"weap");
    for (name, row) in &target.roles {
        if !name.starts_with("weapon.") {
            continue;
        }
        if let Row::Tag(p) = row
            && p.key.group == weap
        {
            for k in std::iter::once(&p.key).chain(&p.precision) {
                add(k, name, "weapon");
            }
        }
    }
    let vehi = map::FourCC(*b"vehi");
    for (name, row) in &target.roles {
        if !name.starts_with("vehicle.") {
            continue;
        }
        if let Row::Tag(p) = row
            && p.key.group == vehi
        {
            for k in std::iter::once(&p.key).chain(&p.precision).chain(&p.also) {
                add(k, name, "vehicle");
            }
        }
    }
    out
}

/// One object's facet, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub facet: String,
    pub object: TagKey,
    pub role: String,
    pub axis: String,
    /// The axis's sandbox.
    pub sandbox: String,
    pub rung: Rung,
    /// The object whose facet it takes ([`Rung::fills`]).
    pub donor: Option<TagKey>,
    /// The model the facet is at home in after the build: the axis's for
    /// a fill or an object at home there, else the object's own (empty
    /// when neither sandbox has a model for the axis).
    pub home: String,
}

/// A portable facet the ladder finds no donor for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{object} ({role}): facet {facet} has no donor on axis {axis}: sandbox {sandbox} has no object at home for the role, its alias or donors.{kind}"
)]
pub struct Gap {
    pub object: TagKey,
    pub role: String,
    pub facet: String,
    pub axis: String,
    pub sandbox: String,
    pub kind: String,
}

/// A role's own row in `s` (no alias): the player rows by name.
enum Own<'a> {
    Tag(&'a TagKey),
    None,
    Missing,
}

fn own_row<'a>(s: &'a Sandbox, role: &str) -> Own<'a> {
    match role {
        "player.multiplayer" => Own::Tag(&s.player_multiplayer),
        "player.campaign" => Own::Tag(&s.player_campaign),
        "player.elite" => match &s.player_elite {
            Some(e) => Own::Tag(&e.unit),
            None => Own::Missing,
        },
        r => match s.roles.get(r) {
            Some(Row::Tag(p)) => Own::Tag(&p.key),
            Some(Row::None) => Own::None,
            None => Own::Missing,
        },
    }
}

fn word(g: Option<Game>) -> String {
    g.map(Game::word).unwrap_or_default().to_owned()
}

/// One subject's facet up the ladder, in the axis's sandbox `x`.
// Gap carries every field its message names; boxing it would change every caller.
#[allow(clippy::result_large_err)]
pub fn climb(set: &Resolved, x: &Sandbox, subject: &Subject, facet: &Facet) -> Result<Step, Gap> {
    let m = model(x, &facet.axis);
    let at_home = |s: &Sandbox| s.id == x.id || m.is_some_and(|m| homes(s, facet).contains(&m));
    let own = owner(set, &subject.object, x);
    let step = |rung: Rung, donor: Option<&TagKey>| Step {
        facet: facet.name.clone(),
        object: subject.object.clone(),
        role: subject.role.clone(),
        axis: facet.axis.clone(),
        sandbox: x.id.clone(),
        rung,
        donor: donor.cloned(),
        home: match rung {
            Rung::Bound | Rung::Absent => word(model(own, &facet.axis)),
            _ => word(m),
        },
    };
    // Check the unit's own row even when the selected HUD sandbox has an
    // Elite of its own. Its row can be the donor, but the AI body has no HUD.
    let lacks_hud = |s: &Sandbox, k: &TagKey| {
        facet.name == "unit.hud"
            && s.player_elite.as_ref().is_some_and(|e| e.hud_donor && e.unit == *k)
    };
    if at_home(own) && !lacks_hud(own, &subject.object) && !lacks_hud(x, &subject.object) {
        return Ok(step(Rung::Own, None));
    }
    if facet.fit == Fit::Bound && !facet.refit {
        return Ok(step(Rung::Bound, None));
    }
    let usable = |k: &TagKey| {
        let source = owner(set, k, x);
        *k != subject.object
            && k.group == subject.object.group
            && at_home(source)
            && !lacks_hud(source, k)
            && !lacks_hud(x, k)
    };
    // A starting role can cover several weapons. Prefer the exact panel
    // where the HUD offers one, keeping the placement role for all swaps.
    if facet.name == "weapon.hud"
        && let Some(Row::Tag(p)) = own.roles.get(&subject.role)
    {
        let panel = if p.key == subject.object {
            p.hud_role.as_deref()
        } else {
            // The precision variant can have a direct row of its own.
            own.roles.iter().find_map(|(name, row)| match row {
                Row::Tag(q) if name.starts_with("weapon.") && q.key == subject.object => Some(name.as_str()),
                _ => None,
            })
        };
        if let Some(role) = panel
            && let Own::Tag(k) = own_row(x, role)
            && usable(k)
        {
            return Ok(step(Rung::Role, Some(k)));
        }
    }
    // A refitted facet still needs a value where the role has no object
    // (a `none` row): it climbs on to the kind donor.
    match own_row(x, &subject.role) {
        Own::Tag(k) if usable(k) => return Ok(step(Rung::Role, Some(k))),
        Own::None if !facet.refit => return Ok(step(Rung::Absent, None)),
        _ => {}
    }
    if let Some(alias) = x.aliases.get(&subject.role) {
        // A port can alias an AI-only item with no HUD. Its player
        // counterpart supplies the panel without changing placements.
        if facet.name == "weapon.hud" && x.weapon_sources.contains_key(&subject.role)
            && let Some(player) = x.weapon_list.get(alias)
            && let Own::Tag(k) = own_row(x, player)
            && usable(k)
        {
            return Ok(step(Rung::Alias, Some(k)));
        }
        match own_row(x, alias) {
            Own::Tag(k) if usable(k) => return Ok(step(Rung::Alias, Some(k))),
            Own::None if !facet.refit => return Ok(step(Rung::Absent, None)),
            _ => {}
        }
    }
    if let Some(role) = x.donors.get(subject.kind)
        && let Own::Tag(k) = own_row(x, role)
        && usable(k)
    {
        return Ok(step(Rung::Donor, Some(k)));
    }
    // A vehicle with no counterpart under the axis's sandbox (a Halo 3
    // vehicle Halo 2 has no role for) keeps its own prompts: a gap there is
    // a missing prompt, not a build that cannot be made.
    if subject.kind == "vehicle" {
        return Ok(step(Rung::Absent, None));
    }
    Err(Gap {
        object: subject.object.clone(),
        role: subject.role.clone(),
        facet: facet.name.clone(),
        axis: facet.axis.clone(),
        sandbox: x.id.clone(),
        kind: subject.kind.to_owned(),
    })
}

/// Every ladder facet of every subject of `target`, in subject order.
pub fn ladder(set: &Resolved, target: &Sandbox, multiplayer: bool) -> Vec<Result<Step, Gap>> {
    let mut out = Vec::new();
    for s in subjects(target, multiplayer) {
        for f in catalogue().facets.iter().filter(|f| f.ladder && f.kind == s.kind) {
            out.push(climb(set, facet_sandbox(set, target, f), &s, f));
        }
    }
    out
}

/// [`ladder`], failing on the first gap: what the build runs.
// Gap carries every field its message names; boxing it would change every caller.
#[allow(clippy::result_large_err)]
pub fn resolve(set: &Resolved, target: &Sandbox, multiplayer: bool) -> Result<Vec<Step>, Gap> {
    ladder(set, target, multiplayer).into_iter().collect()
}

/// What `h2 sandbox explain` prints for one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The target's id (a mix's, or one sandbox's).
    pub target: String,
    /// Each axis and its sandbox.
    pub axes: Vec<(String, String)>,
    pub steps: Vec<Step>,
    pub gaps: Vec<Gap>,
    /// The facets not on the ladder: each with its axis's sandbox, whose
    /// table gives it today.
    pub tables: Vec<(String, String, String)>,
}

/// The ladder's steps for `target` (a sandbox of `set`, or a mix added
/// with [`Resolved::add_mix`]), every gap listed rather than the first.
pub fn explain(set: &Resolved, target: &str, multiplayer: bool) -> Result<Report, String> {
    let t = set.get(target).ok_or_else(|| format!("{target}: not a sandbox of the set"))?;
    let axes = catalogue()
        .axes
        .iter()
        .map(|a| (a.clone(), axis_sandbox(set, t, a).id.clone()))
        .collect();
    let mut steps = Vec::new();
    let mut gaps = Vec::new();
    for r in ladder(set, t, multiplayer) {
        match r {
            Ok(s) => steps.push(s),
            Err(g) => gaps.push(g),
        }
    }
    let tables = catalogue()
        .facets
        .iter()
        .filter(|f| !f.ladder)
        .map(|f| (f.name.clone(), f.axis.clone(), axis_sandbox(set, t, &f.axis).id.clone()))
        .collect();
    Ok(Report {
        target: t.id.clone(),
        axes,
        steps,
        gaps,
        tables,
    })
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.target)?;
        let axes: Vec<String> = self.axes.iter().map(|(a, s)| format!("{a}={s}")).collect();
        writeln!(f, "axes: {}", axes.join(" "))?;
        let mut facets: Vec<&str> = Vec::new();
        for s in &self.steps {
            if !facets.contains(&s.facet.as_str()) {
                facets.push(&s.facet);
            }
        }
        for name in facets {
            writeln!(f)?;
            writeln!(f, "{name}")?;
            for s in self.steps.iter().filter(|s| s.facet == name) {
                let from = match &s.donor {
                    Some(d) => format!(" <- {d}"),
                    None => String::new(),
                };
                writeln!(f, "  {:<9} {:<28} {}{from}  [{}: {}, home {}]", s.rung.label(), s.role, s.object, s.axis, s.sandbox, s.home)?;
            }
        }
        if !self.gaps.is_empty() {
            writeln!(f)?;
            writeln!(f, "gaps (the build fails):")?;
            for g in &self.gaps {
                writeln!(f, "  {g}")?;
            }
        }
        writeln!(f)?;
        writeln!(f, "not on the ladder yet (the axis's sandbox's own tables):")?;
        for (name, axis, sandbox) in &self.tables {
            writeln!(f, "  {name:<18} {axis:<9} {sandbox}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "facets_tests.rs"]
mod tests;
