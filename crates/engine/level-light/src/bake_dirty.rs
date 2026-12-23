//! What an edit invalidates of a level's baked lighting, and the smallest
//! bake that mends it (docs/apps/studio/light-lens.md, "Bake in the
//! background"; docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Keeping the bake current").
//!
//! No edit hook is needed: the bake's own inputs are a value ([`Inputs`]:
//! the recipe, each BSP's structure checksum, the scenario's light state as
//! named parts, the materials' look), so an edit is the [`diff`] of the
//! inputs the bundle on disc was baked from against the inputs now.
//!
//! ```text
//! Inputs(baked) ── diff ──> [Edit { cause, reach }] ── Dirty::mark ──> per BSP: whole | areas
//! Dirty ── plan(caps, areas) ──> [Piece::Bsp(n) | Piece::Pages{bsp, pages}] ──> the baker
//! ```
//!
//! | Edit | Cause | Reach | Smallest bake today |
//! |---|---|---|---|
//! | the recipe (density, shade density, sun size, sky gain, texels per metre) | [`Cause::Recipe`] | the map | each BSP, reusing caches that still match |
//! | a sky and its sun (`sky[i]`) | [`Cause::Sky`] | the map | each BSP, from its caches |
//! | a `ligh` definition | [`Cause::Light`] | the map, or the areas its fixtures reach | those areas' pages when the page seam resolves them, else the BSPs |
//! | a light fixture placed, moved, changed or removed | [`Cause::Light`] | the areas it reaches (old and new place) | the same |
//! | a BSP's structure | [`Cause::Geometry`] | that BSP | the whole BSP and its retrace (the caches are keyed by the checksum) |
//! | a material's look | [`Cause::Material`] | the BSPs it appears in, else the map | the whole BSP; the state hash does not take materials yet ("What the baker cannot do") |
//! | no bundle yet | [`Cause::FirstBake`] | the map | each BSP, with a trace |
//! | a bundle of another state at open | [`Cause::Stale`] | each such BSP | the BSP, from its caches |
use std::collections::{BTreeMap, BTreeSet};

use level_packs::lightmap_recipe::Recipe;

/// The bake's inputs, as far as an edit can change them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    /// The recipe's fields by name, as text (`recipe_fields`).
    pub recipe: Vec<(String, String)>,
    pub map_checksum: u32,
    /// Each BSP's structure checksum.
    pub structures: BTreeMap<u16, u32>,
    /// The scenario's light state (`tags::bake_lights::read`): `sky[i] <path>`,
    /// `fixture[i] <ligh path>`, `ligh <path>`.
    pub lights: Vec<(String, Vec<u8>)>,
    /// Each shader the level's materials read, by path, with a hash of the
    /// fields the bake takes (bounce colour, glow).
    pub materials: BTreeMap<String, u64>,
}

/// The recipe fields in the bake state hash. Tier only selects quality.
pub fn recipe_fields(r: &Recipe) -> Vec<(String, String)> {
    vec![
        ("density".into(), r.density.to_string()),
        ("shade density".into(), r.shade_density.to_string()),
        ("sun size".into(), r.sun_radius_deg.to_string()),
        ("sky gain".into(), r.sky_gain.to_string()),
        ("texels per metre".into(), r.texels_per_metre.map_or_else(|| "auto".into(), |v| v.to_string())),
    ]
}

/// Why lighting is out of date, in the editor's words.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// No bundle of the BSP has been baked.
    FirstBake,
    /// A bundle of another state is there and nothing says what changed
    /// (a level opened out of date).
    Stale,
    Recipe(String),
    /// A sky (its path).
    Sky(String),
    /// A light fixture or light definition (its path).
    Light(String),
    Geometry,
    /// A material (its shader path).
    Material(String),
}

impl Cause {
    /// A short phrase for the foot line and the agent API.
    pub fn words(&self) -> String {
        match self {
            Cause::FirstBake => "first bake".into(),
            Cause::Stale => "lighting out of date".into(),
            Cause::Recipe(field) => format!("lighting setting: {field}"),
            Cause::Sky(sky) => format!("sky: {}", short(sky)),
            Cause::Light(light) => format!("light: {}", short(light)),
            Cause::Geometry => "geometry".into(),
            Cause::Material(m) => format!("material: {}", short(m)),
        }
    }
}

/// The last path segment of a tag path.
fn short(name: &str) -> &str {
    name.rsplit(['\\', '/']).next().unwrap_or(name)
}

/// What an edit reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Every BSP.
    Map,
    Bsp(u16),
    /// These areas (clusters) of one BSP.
    Areas { bsp: u16, areas: BTreeSet<u32> },
}

/// One invalidation: why, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub cause: Cause,
    pub reach: Reach,
}

/// What the page seam needs the editor to know: which areas a fixture
/// touches and which lightmap pages an area's surfaces use. `None` is
/// "unknown", which makes the reach wider (the BSP, the map), never
/// narrower.
pub trait Areas {
    /// The BSP and areas a fixture row (`fixture[i]` part bytes) lights,
    /// light range included.
    fn fixture_reach(&self, row: &[u8]) -> Option<(u16, BTreeSet<u32>)>;
    /// The lightmap pages the surfaces of `areas` of `bsp` are drawn on.
    fn pages_of(&self, bsp: u16, areas: &BTreeSet<u32>) -> Option<BTreeSet<u32>>;
}

/// No page knowledge: every reach is as wide as it can be.
pub struct NoAreas;

impl Areas for NoAreas {
    fn fixture_reach(&self, _: &[u8]) -> Option<(u16, BTreeSet<u32>)> {
        None
    }

    fn pages_of(&self, _: u16, _: &BTreeSet<u32>) -> Option<BTreeSet<u32>> {
        None
    }
}

/// The part named `name` with the index in `fixture[i] <ligh>` taken off:
/// a fixture is told by its ligh and its row, not its slot, so a fixture
/// inserted before others does not read as all of them changed.
fn fixture_ligh(part: &str) -> Option<&str> {
    let rest = part.strip_prefix("fixture[")?;
    Some(rest.split_once("] ")?.1)
}

/// The edits that take `baked` to `now`. With `baked` `None` the level has
/// no bundle: one [`Cause::FirstBake`] over the map.
pub fn diff(baked: Option<&Inputs>, now: &Inputs, areas: &dyn Areas) -> Vec<Edit> {
    let Some(old) = baked else {
        return vec![Edit { cause: Cause::FirstBake, reach: Reach::Map }];
    };
    let mut out = Vec::new();
    let map = |cause| Edit { cause, reach: Reach::Map };
    if old.map_checksum != now.map_checksum {
        out.push(map(Cause::Geometry));
    }
    for (name, value) in &now.recipe {
        if old.recipe.iter().find(|(n, _)| n == name).is_none_or(|(_, v)| v != value) {
            out.push(map(Cause::Recipe(name.clone())));
        }
    }
    // Geometry: a BSP whose structure changed, appeared or went.
    let bsps: BTreeSet<u16> = old.structures.keys().chain(now.structures.keys()).copied().collect();
    for b in bsps {
        if old.structures.get(&b) != now.structures.get(&b) {
            out.push(Edit { cause: Cause::Geometry, reach: Reach::Bsp(b) });
        }
    }
    // Skies and ligh definitions by name; fixtures as multisets of rows.
    let named = |l: &'_ [(String, Vec<u8>)], prefix: &str| -> BTreeMap<String, Vec<u8>> {
        l.iter().filter(|(n, _)| n.starts_with(prefix)).cloned().collect()
    };
    for prefix in ["sky[", "ligh "] {
        let (a, b) = (named(&old.lights, prefix), named(&now.lights, prefix));
        let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for n in names.into_iter().filter(|n| a.get(*n) != b.get(*n)) {
            if prefix == "sky[" {
                out.push(map(Cause::Sky(n.clone())));
            } else {
                let path = n.strip_prefix("ligh ").unwrap_or(n);
                let rows = |l: &[(String, Vec<u8>)]| -> Vec<Vec<u8>> {
                    l.iter().filter(|(p, _)| fixture_ligh(p) == Some(path)).map(|(_, r)| r.clone()).collect()
                };
                let mut reach = Some(BTreeMap::<u16, BTreeSet<u32>>::new());
                for row in rows(&old.lights).iter().chain(rows(&now.lights).iter()) {
                    match (reach.as_mut(), areas.fixture_reach(row)) {
                        (Some(r), Some((b, a))) => r.entry(b).or_default().extend(a),
                        _ => reach = None,
                    }
                }
                out.extend(reach_edits(Cause::Light(path.to_owned()), reach));
            }
        }
    }
    let fixtures = |l: &[(String, Vec<u8>)]| -> Vec<(String, Vec<u8>)> {
        l.iter().filter(|(n, _)| n.starts_with("fixture[")).map(|(n, r)| (fixture_ligh(n).unwrap_or(n).to_owned(), r.clone())).collect()
    };
    let (mut gone, mut came) = (fixtures(&old.lights), fixtures(&now.lights));
    // Rows in both are unchanged, whatever their slot.
    gone.retain(|g| match came.iter().position(|c| c == g) {
        Some(i) => {
            came.swap_remove(i);
            false
        }
        None => true,
    });
    let mut by_ligh: BTreeMap<String, Option<BTreeMap<u16, BTreeSet<u32>>>> = BTreeMap::new();
    for (ligh, row) in gone.iter().chain(came.iter()) {
        let entry = by_ligh.entry(ligh.clone()).or_insert_with(|| Some(BTreeMap::new()));
        match (entry.as_mut(), areas.fixture_reach(row)) {
            (Some(r), Some((b, a))) => r.entry(b).or_default().extend(a),
            _ => *entry = None,
        }
    }
    for (ligh, reach) in by_ligh {
        out.extend(reach_edits(Cause::Light(ligh), reach));
    }
    // Materials.
    let names: BTreeSet<&String> = old.materials.keys().chain(now.materials.keys()).collect();
    for n in names.into_iter().filter(|n| old.materials.get(*n) != now.materials.get(*n)) {
        out.push(map(Cause::Material(n.clone())));
    }
    out
}

/// A cause's edits over the areas it reaches, or over the map where they
/// are not known.
fn reach_edits(cause: Cause, reach: Option<BTreeMap<u16, BTreeSet<u32>>>) -> Vec<Edit> {
    match reach {
        Some(r) if !r.is_empty() => r
            .into_iter()
            .map(|(bsp, areas)| Edit { cause: cause.clone(), reach: Reach::Areas { bsp, areas } })
            .collect(),
        _ => vec![Edit { cause, reach: Reach::Map }],
    }
}

/// A BSP's dirty part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BspDirty {
    /// The whole BSP, since which mark, and why.
    whole: Option<(u64, BTreeSet<Cause>)>,
    /// Areas dirty on their own, each since which mark.
    areas: BTreeMap<u32, u64>,
    /// Why the areas are dirty.
    causes: BTreeSet<Cause>,
}

/// A bake the baker can run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Bsp(u16),
    /// Some pages of a BSP (`h2 lighting lightmaps --bsp N --pages ...`),
    /// for these areas.
    Pages { bsp: u16, areas: BTreeSet<u32>, pages: BTreeSet<u32> },
}

impl Piece {
    pub fn bsp(&self) -> u16 {
        match self {
            Piece::Bsp(b) | Piece::Pages { bsp: b, .. } => *b,
        }
    }
}

/// What the baker can do today.
#[derive(Clone, Copy, Debug)]
pub struct Caps {
    /// `--pages`: a BSP's pages alone, the rest carried from the bundle before.
    pub pages: bool,
}

/// What is out of date, per BSP, with the mark it was last touched at.
#[derive(Clone, Debug, Default)]
pub struct Dirty {
    /// Every BSP of the map.
    bsps: BTreeSet<u16>,
    marks: u64,
    by_bsp: BTreeMap<u16, BspDirty>,
}

impl Dirty {
    pub fn new(bsps: impl IntoIterator<Item = u16>) -> Self {
        Self { bsps: bsps.into_iter().collect(), ..Self::default() }
    }

    /// Sets the map's BSPs (a map opened, a BSP list read).
    pub fn set_bsps(&mut self, bsps: impl IntoIterator<Item = u16>) {
        self.bsps = bsps.into_iter().collect();
        self.by_bsp.retain(|b, _| self.bsps.contains(b));
    }

    pub fn bsps(&self) -> &BTreeSet<u16> {
        &self.bsps
    }

    /// The mark now: a bake started at it covers every mark up to it.
    pub fn mark_now(&self) -> u64 {
        self.marks
    }

    /// Takes `edit` in.
    pub fn mark(&mut self, edit: &Edit) {
        self.marks += 1;
        let at = self.marks;
        match &edit.reach {
            Reach::Map => {
                // A map whose BSPs are not read yet has the one every map has.
                let all = if self.bsps.is_empty() { BTreeSet::from([0]) } else { self.bsps.clone() };
                for b in all {
                    self.whole(b, at, &edit.cause);
                }
            }
            Reach::Bsp(b) => self.whole(*b, at, &edit.cause),
            Reach::Areas { bsp, areas } => {
                let d = self.by_bsp.entry(*bsp).or_default();
                for a in areas {
                    d.areas.insert(*a, at);
                }
                d.causes.insert(edit.cause.clone());
            }
        }
    }

    fn whole(&mut self, bsp: u16, at: u64, cause: &Cause) {
        let d = self.by_bsp.entry(bsp).or_default();
        let (since, causes) = d.whole.get_or_insert_with(|| (at, BTreeSet::new()));
        *since = at;
        causes.insert(cause.clone());
    }

    /// Takes every edit of a [`diff`] in.
    pub fn mark_all(&mut self, edits: &[Edit]) {
        for e in edits {
            self.mark(e);
        }
    }

    pub fn is_clean(&self) -> bool {
        self.by_bsp.values().all(|d| d.whole.is_none() && d.areas.is_empty())
    }

    /// Whether `piece`'s BSP has been touched since mark `since`.
    pub fn touched_since(&self, bsp: u16, since: u64) -> bool {
        self.by_bsp.get(&bsp).is_some_and(|d| {
            d.whole.as_ref().is_some_and(|(at, _)| *at > since) || d.areas.values().any(|at| *at > since)
        })
    }

    /// A bake of `piece`, started at mark `started`, ended well: what it
    /// covered is clean, unless touched again since.
    pub fn clean(&mut self, piece: &Piece, started: u64) {
        let Some(d) = self.by_bsp.get_mut(&piece.bsp()) else { return };
        match piece {
            Piece::Bsp(_) => {
                if d.whole.as_ref().is_some_and(|(at, _)| *at <= started) {
                    d.whole = None;
                }
                d.areas.retain(|_, at| *at > started);
            }
            Piece::Pages { areas, .. } => {
                d.areas.retain(|a, at| !areas.contains(a) || *at > started);
            }
        }
        if d.areas.is_empty() {
            d.causes.clear();
        }
        if d.whole.is_none() && d.areas.is_empty() {
            self.by_bsp.remove(&piece.bsp());
        }
    }

    /// The BSPs wholly dirty and the areas dirty on their own.
    pub fn units(&self) -> Units {
        let mut u = Units::default();
        for (b, d) in &self.by_bsp {
            if d.whole.is_some() {
                u.whole.push(*b);
            }
            if !d.areas.is_empty() {
                u.areas.push((*b, d.areas.keys().copied().collect()));
            }
        }
        u
    }

    /// Why anything is dirty.
    pub fn causes(&self) -> BTreeSet<Cause> {
        self.by_bsp
            .values()
            .flat_map(|d| d.whole.iter().flat_map(|(_, c)| c.iter().cloned()).chain(d.causes.iter().cloned()))
            .collect()
    }

    /// The pieces to bake, `active`'s BSP (the one the viewport shows) first.
    pub fn plan(&self, caps: Caps, areas: &dyn Areas, active: Option<u16>) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::new();
        for (b, d) in &self.by_bsp {
            if d.whole.is_some() {
                out.push(Piece::Bsp(*b));
                continue;
            }
            if d.areas.is_empty() {
                continue;
            }
            let set: BTreeSet<u32> = d.areas.keys().copied().collect();
            let pages = caps.pages.then(|| areas.pages_of(*b, &set)).flatten().filter(|p| !p.is_empty());
            out.push(match pages {
                Some(pages) => Piece::Pages { bsp: *b, areas: set, pages },
                None => Piece::Bsp(*b),
            });
        }
        out.sort_by_key(|p| (Some(p.bsp()) != active, p.bsp()));
        out
    }
}

/// What is dirty, as counts for the foot line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Units {
    /// BSPs dirty as a whole.
    pub whole: Vec<u16>,
    /// BSPs with some areas dirty on their own.
    pub areas: Vec<(u16, Vec<u32>)>,
}

impl Units {
    /// The areas to say: each dirty area, and a BSP dirty as a whole.
    pub fn count(&self) -> usize {
        self.whole.len() + self.areas.iter().filter(|(b, _)| !self.whole.contains(b)).map(|(_, a)| a.len()).sum::<usize>()
    }
}

#[cfg(test)]
mod tests;
