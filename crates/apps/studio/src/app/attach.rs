//! The parts of an object that come and go, as groups (`model.attachments`,
//! `model.render {parts}`; docs/apps/studio/agent-api/agent-api-models.md,
//! "`model.*`"): parts that replace each other are one choice (the
//! Warthog's turret: chaingun, gauss or none), parts that only come off are
//! a switch (its wheels, its windshield).
//!
//! Nothing here knows a vehicle. The groups come from the `hlmt`:
//!
//! - **Child objects** (a variant's `objects`). Two that no variant has
//!   together replace each other: at one marker first, then across markers.
//!   Any of them can be off.
//! - **Regions.** The permutations the variants draw a region with, less
//!   the ones that are only its look when damaged (a permutation a damage
//!   state names). Two or more are a choice. One is a switch when a variant
//!   or a damage state hides the region, or when the region breaks by itself:
//!   its own damage section holds less of the health than the body's. The
//!   body is what the largest section breaks (the Warthog's hull 0.5, a
//!   wheel 0.12, the windshield 0.05).
//! - Switches whose names differ by the side alone (`lf_wheel`, `rb_wheel`)
//!   are one, `wheels`; each stays a part that can be set by itself.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use map::{Map, TagId};
use scenario_edit::native_view::invert;
use scenario_edit::native_view::preview::{self, Matrix, Pickable, Piece};
use serde_json::{Value, json};
use tags::object::{Context, ResolvedModel};

use super::tag_raw::{elements, string_at, tag_data, tag_id, tag_ref, word};

/// `hlmt +0x50`, `+0x60`, `+0x70`: the variants, the damage information and
/// the regions (`crates/formats/tag-defs-data/defs/hlmt.txt`, as every
/// offset below).
const VARIANTS: (usize, usize) = (0x50, 0x38);
const DAMAGE: (usize, usize) = (0x60, 0xf8);
const REGIONS: (usize, usize) = (0x70, 0x10);
/// In a variant: its regions and its child objects.
const VARIANT_REGIONS: (usize, usize) = (0x14, 0x14);
const VARIANT_OBJECTS: (usize, usize) = (0x1c, 0x10);
/// In a variant's region: its permutations; in one: its damage states.
const CHOICES: (usize, usize) = (0x8, 0x20);
const STATES: (usize, usize) = (0xc, 0x18);
/// In the damage information: the sections; in one: the responses.
const SECTIONS: (usize, usize) = (0xbc, 0x38);
const RESPONSES: (usize, usize) = (0xc, 0x50);
const RESPONSE_REGION: usize = 0x1c;
/// The option that draws none of a choice's parts.
const NONE: &str = "none";
/// Child objects of child objects are drawn this deep.
const DEPTH: usize = 3;

/// A child object a variant attaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attached {
    pub marker: String,
    /// Empty: the child's origin.
    pub child_marker: String,
    pub object: TagId,
    pub name: String,
}

/// One permutation a variant draws a region with (`None`: it hides it),
/// and the ones its damage states name.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Choice {
    pub permutation: Option<String>,
    pub probability: f32,
    pub states: Vec<Option<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Variant {
    pub regions: Vec<(String, Vec<Choice>)>,
    pub objects: Vec<Attached>,
}

/// What the `hlmt` says of its parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Authored {
    /// The regions, each with its permutations.
    pub regions: Vec<(String, Vec<String>)>,
    pub variants: Vec<Variant>,
    /// The share of the health of the smallest damage section that puts
    /// each region in a state; a region no section touches is not in it.
    pub shares: BTreeMap<String, f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Choice,
    Switch,
}

/// What a part is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Draw {
    Object(Attached),
    /// A region with a permutation, or hidden.
    Region(String, Option<String>),
}

/// One part of a group: an option of a choice, a member of a switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub name: String,
    pub draw: Draw,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    pub name: String,
    pub kind: Kind,
    pub parts: Vec<Part>,
}

impl Group {
    /// What it can be set to.
    pub fn options(&self) -> Vec<&str> {
        match self.kind {
            Kind::Switch => vec!["on", "off"],
            Kind::Choice => {
                let mut out: Vec<&str> = self.parts.iter().map(|p| p.name.as_str()).collect();
                // A child object can always be left off.
                if self.parts.iter().any(|p| matches!(p.draw, Draw::Object(_))) {
                    out.push(NONE);
                }
                out
            }
        }
    }

    /// What it is set to: an option, or `some` for a switch whose parts
    /// differ.
    pub fn current(&self) -> &str {
        match self.kind {
            Kind::Choice => self.parts.iter().find(|p| p.on).map_or(NONE, |p| p.name.as_str()),
            Kind::Switch if self.parts.iter().all(|p| p.on) => "on",
            Kind::Switch if self.parts.iter().any(|p| p.on) => "some",
            Kind::Switch => "off",
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "name": self.name,
            "kind": match self.kind { Kind::Choice => "choice", Kind::Switch => "switch" },
            "options": self.options(),
            "current": self.current(),
            "parts": self.parts.iter().map(|p| match &p.draw {
                Draw::Object(o) => json!({
                    "name": p.name, "on": p.on, "object": o.name, "tag": tag_id(o.object), "marker": o.marker,
                }),
                Draw::Region(region, permutation) => json!({
                    "name": p.name, "on": p.on, "region": region, "permutation": permutation,
                }),
            }).collect::<Vec<_>>(),
        })
    }
}

fn float(b: &[u8], at: usize) -> f32 {
    f32::from_bits(word(b, at).unwrap_or(0))
}

/// The name at `at`, `None` for the empty string ID.
fn named(ctx: &Context, b: &[u8], at: usize) -> Option<String> {
    string_at(ctx, b, at).filter(|s| !s.is_empty())
}

/// A choice's or a state's permutation: the name at `+0`, hidden when it is
/// empty and the index at `+4` is -1; the outer `None` for one that names
/// nothing and hides nothing.
fn permutation(ctx: &Context, b: &[u8]) -> Option<Option<String>> {
    match named(ctx, b, 0) {
        Some(name) => Some(Some(name)),
        None => (word(b, 0) == Some(0) && b.get(4) == Some(&0xff)).then_some(None),
    }
}

/// The parts of model `hlmt`, from its bytes.
pub(crate) fn authored(ctx: &Context, hlmt: TagId) -> Result<Authored, String> {
    let root = tag_data(ctx, hlmt).ok_or("the model has no tag data")?;
    let block = |b: &[u8], (at, size): (usize, usize)| elements(ctx, b, at, size);
    let regions = block(root, REGIONS)
        .into_iter()
        .map(|r| {
            let permutations = elements(ctx, r, 0x8, 0x8).into_iter().filter_map(|p| named(ctx, p, 0)).collect();
            (named(ctx, r, 0).unwrap_or_default(), permutations)
        })
        .collect();
    let choice = |c: &[u8]| {
        Some(Choice {
            permutation: permutation(ctx, c)?,
            probability: float(c, 0x8),
            states: block(c, STATES).into_iter().filter_map(|s| permutation(ctx, s)).collect(),
        })
    };
    let attached = |o: &[u8]| {
        let object = tag_ref(o, 0x8)?;
        Some(Attached {
            marker: named(ctx, o, 0).unwrap_or_default(),
            child_marker: named(ctx, o, 4).unwrap_or_default(),
            object,
            name: ctx.catalog.get(object).and_then(|t| t.name.clone()).unwrap_or_else(|| tag_id(object)),
        })
    };
    let variants = block(root, VARIANTS)
        .into_iter()
        .map(|v| Variant {
            regions: block(v, VARIANT_REGIONS)
                .into_iter()
                .filter_map(|r| Some((named(ctx, r, 0)?, block(r, CHOICES).into_iter().filter_map(choice).collect())))
                .collect(),
            objects: block(v, VARIANT_OBJECTS).into_iter().filter_map(attached).collect(),
        })
        .collect();
    let mut shares: BTreeMap<String, f32> = BTreeMap::new();
    for info in block(root, DAMAGE) {
        for section in block(info, SECTIONS) {
            let share = float(section, 0x8);
            // The whole object's own section (1) breaks everything, and one
            // with no share is not broken by itself.
            if !(share > 0.0 && share < 1.0) {
                continue;
            }
            for region in block(section, RESPONSES).into_iter().filter_map(|r| named(ctx, r, RESPONSE_REGION)) {
                let held = shares.entry(region).or_insert(share);
                *held = held.min(share);
            }
        }
    }
    Ok(Authored { regions, variants, shares })
}

/// A tag path's last name.
fn leaf(name: &str) -> &str {
    name.rsplit(['\\', '/']).next().unwrap_or(name)
}

/// The likeliest choice, the first of equals: what the preview draws where
/// the game would throw a die.
fn likeliest(choices: &[Choice]) -> Option<&Choice> {
    choices.iter().fold(None, |best: Option<&Choice>, c| match best {
        Some(b) if b.probability >= c.probability => Some(b),
        _ => Some(c),
    })
}

impl Authored {
    /// What variant `shown` draws `region` with; the outer `None` when it
    /// leaves the region out.
    fn picked(&self, shown: Option<usize>, region: &str) -> Option<Option<String>> {
        let variant = self.variants.get(shown?)?;
        let (_, choices) = variant.regions.iter().find(|(r, _)| r == region)?;
        likeliest(choices).map(|c| c.permutation.clone())
    }

    /// The groups, set as variant `shown` has them.
    pub fn groups(&self, shown: Option<usize>) -> Vec<Group> {
        let mut out = self.object_groups(shown);
        out.extend(self.region_groups(shown));
        let mut out = paired(out);
        let mut taken = BTreeSet::new();
        for g in &mut out {
            if !taken.insert(g.name.clone()) {
                g.name = format!("{} (region)", g.name);
                taken.insert(g.name.clone());
            }
        }
        out
    }

    fn object_groups(&self, shown: Option<usize>) -> Vec<Group> {
        // Every child object once, with the variants that attach it.
        let mut seen: Vec<(&Attached, BTreeSet<usize>)> = Vec::new();
        for (v, variant) in self.variants.iter().enumerate() {
            for o in &variant.objects {
                match seen.iter_mut().find(|(a, _)| *a == o) {
                    Some((_, uses)) => {
                        uses.insert(v);
                    }
                    None => seen.push((o, BTreeSet::from([v]))),
                }
            }
        }
        let replaces = |i: usize, j: usize| seen[i].1.is_disjoint(&seen[j].1);
        // At one marker first, so a part finds the one it stands in for
        // before one elsewhere that happens never to be with it.
        let mut slots: Vec<Vec<usize>> = Vec::new();
        for i in 0..seen.len() {
            let here = |s: &Vec<usize>| s.iter().all(|&j| seen[j].0.marker == seen[i].0.marker && replaces(i, j));
            match slots.iter_mut().find(|s| here(s)) {
                Some(s) => s.push(i),
                None => slots.push(vec![i]),
            }
        }
        let mut merged: Vec<Vec<usize>> = Vec::new();
        for slot in slots {
            let apart = |m: &Vec<usize>| {
                m.iter().all(|&j| slot.iter().all(|&i| replaces(i, j) && seen[i].0.object != seen[j].0.object))
            };
            match merged.iter_mut().find(|m| apart(m)) {
                Some(m) => m.extend(slot),
                None => merged.push(slot),
            }
        }
        merged
            .into_iter()
            .map(|slot| {
                let on = |i: usize| shown.is_some_and(|v| seen[i].1.contains(&v));
                let first = seen[slot[0]].0;
                let name = (if first.marker.is_empty() { leaf(&first.name) } else { first.marker.as_str() }).to_owned();
                let kind = if slot.len() > 1 { Kind::Choice } else { Kind::Switch };
                let parts = slot
                    .iter()
                    .map(|&i| {
                        let o = seen[i].0;
                        let same = slot.iter().filter(|&&j| leaf(&seen[j].0.name) == leaf(&o.name)).count();
                        Part {
                            name: match kind {
                                Kind::Switch => name.clone(),
                                Kind::Choice if same > 1 => format!("{} ({})", o.name, o.marker),
                                Kind::Choice => leaf(&o.name).to_owned(),
                            },
                            draw: Draw::Object(o.clone()),
                            on: on(i),
                        }
                    })
                    .collect();
                Group { name, kind, parts }
            })
            .collect()
    }

    fn region_groups(&self, shown: Option<usize>) -> Vec<Group> {
        let body = self.shares.values().copied().fold(0.0_f32, f32::max);
        let mut out = Vec::new();
        for (region, permutations) in &self.regions {
            let choices: Vec<&Choice> = self
                .variants
                .iter()
                .flat_map(|v| &v.regions)
                .filter(|(r, _)| r == region)
                .flat_map(|(_, c)| c)
                .collect();
            let picked = self.picked(shown, region).unwrap_or_else(|| permutations.first().cloned());
            // A permutation another one becomes when damaged is that one's
            // look, no other part.
            let look = |name: &str| {
                choices
                    .iter()
                    .filter(|c| c.permutation.as_deref() != Some(name))
                    .any(|c| c.states.iter().any(|s| s.as_deref() == Some(name)))
            };
            let mut drawn: Vec<&str> = Vec::new();
            for name in choices.iter().filter_map(|c| c.permutation.as_deref()) {
                if !drawn.contains(&name) && !look(name) {
                    drawn.push(name);
                }
            }
            if drawn.is_empty() {
                drawn.extend(permutations.first().map(String::as_str));
            }
            let hides = choices.iter().any(|c| c.permutation.is_none() || c.states.iter().any(Option::is_none));
            let breaks = self.shares.get(region).is_some_and(|&s| s < body);
            let part = |name: &str, permutation: Option<&str>, on: bool| Part {
                name: name.to_owned(),
                draw: Draw::Region(region.clone(), permutation.map(str::to_owned)),
                on,
            };
            if drawn.len() > 1 {
                // The shown variant can draw it damaged: that is a choice too.
                if let Some(p) = picked.as_deref()
                    && !drawn.contains(&p)
                {
                    drawn.push(p);
                }
                let mut parts: Vec<Part> = drawn.iter().map(|&p| part(p, Some(p), picked.as_deref() == Some(p))).collect();
                if hides || breaks {
                    parts.push(part(NONE, None, picked.is_none()));
                }
                out.push(Group { name: region.clone(), kind: Kind::Choice, parts });
            } else if (hides || breaks) && !drawn.is_empty() {
                let look = picked.as_deref().unwrap_or(drawn[0]);
                out.push(Group {
                    name: region.clone(),
                    kind: Kind::Switch,
                    parts: vec![part(region, Some(look), picked.is_some())],
                });
            }
        }
        out
    }
}

/// `name` without the words that say which side it is on; `None` when it
/// has none, or nothing else.
fn without_side(name: &str) -> Option<String> {
    const SIDES: [&str; 18] = [
        "l", "r", "f", "b", "lf", "rf", "lb", "rb", "fl", "fr", "bl", "br", "left", "right", "front", "back", "rear", "mid",
    ];
    let words: Vec<&str> = name.split('_').collect();
    let rest: Vec<&str> = words.iter().copied().filter(|w| !SIDES.contains(w)).collect();
    (rest.len() < words.len() && !rest.is_empty()).then(|| rest.join("_"))
}

/// The switches that differ by side alone made one, where the first of
/// them was.
fn paired(groups: Vec<Group>) -> Vec<Group> {
    let key = |g: &Group| {
        let object = matches!(g.parts.first()?.draw, Draw::Object(_));
        (g.kind == Kind::Switch).then(|| without_side(&g.name)).flatten().map(|k| (object, k))
    };
    let mut count: BTreeMap<(bool, String), usize> = BTreeMap::new();
    for k in groups.iter().filter_map(key) {
        *count.entry(k).or_default() += 1;
    }
    let mut out: Vec<Group> = Vec::new();
    let mut at: BTreeMap<(bool, String), usize> = BTreeMap::new();
    for g in groups {
        match key(&g).filter(|k| count.get(k).is_some_and(|&n| n > 1)) {
            None => out.push(g),
            Some(k) => match at.get(&k) {
                Some(&i) => out[i].parts.extend(g.parts),
                None => {
                    at.insert(k.clone(), out.len());
                    out.push(Group { name: format!("{}s", k.1), ..g });
                }
            },
        }
    }
    out
}

/// On or off, as a switch or one of its parts is given it.
fn switch(name: &str, value: &Value) -> Result<bool, String> {
    match value {
        Value::Bool(on) => Ok(*on),
        Value::String(s) if s == "on" => Ok(true),
        Value::String(s) if s == "off" => Ok(false),
        other => Err(format!("{name}: on or off, not {other}")),
    }
}

/// Sets `groups` as `asked` names them: a choice by one of its options, a
/// switch by on or off, and one part of a switch by its own name, which
/// wins over the switch.
pub(crate) fn choose(groups: &mut [Group], asked: &serde_json::Map<String, Value>) -> Result<(), String> {
    let mut parts = Vec::new();
    for (name, value) in asked {
        let Some(g) = groups.iter_mut().find(|g| g.name == *name) else {
            parts.push((name, value));
            continue;
        };
        match g.kind {
            Kind::Switch => {
                let on = switch(name, value)?;
                g.parts.iter_mut().for_each(|p| p.on = on);
            }
            Kind::Choice => {
                let want = value.as_str().filter(|w| g.options().contains(w)).map(str::to_owned);
                let want = want.ok_or_else(|| format!("{name}: one of {}, not {value}", g.options().join(", ")))?;
                g.parts.iter_mut().for_each(|p| p.on = p.name == want);
            }
        }
    }
    for (name, value) in parts {
        let part = groups
            .iter_mut()
            .filter(|g| g.kind == Kind::Switch)
            .flat_map(|g| &mut g.parts)
            .find(|p| p.name == *name);
        match part {
            Some(p) => p.on = switch(name, value)?,
            None => {
                let has: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
                return Err(if has.is_empty() {
                    format!("{name}: the model has no part that comes and goes")
                } else {
                    format!("the model has no part {name:?} that comes and goes (it has {})", has.join(", "))
                });
            }
        }
    }
    Ok(())
}

/// What `groups` draw: a pick for each region they are of, and the child
/// objects.
fn drawn(groups: &[Group]) -> (Vec<(String, Option<String>)>, Vec<&Attached>) {
    let mut picks = Vec::new();
    let mut objects = Vec::new();
    for (kind, part) in groups.iter().flat_map(|g| g.parts.iter().map(|p| (g.kind, p))) {
        match &part.draw {
            Draw::Object(o) if part.on => objects.push(o),
            Draw::Region(r, p) if part.on => picks.push((r.clone(), p.clone())),
            Draw::Region(r, _) if kind == Kind::Switch => picks.push((r.clone(), None)),
            _ => {}
        }
    }
    (picks, objects)
}

/// `object`, whose model is `model`, with its parts as `groups` have them:
/// itself first at `at`, then its child objects at their markers, each as
/// its own default variant.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    (object, model): (TagId, &ResolvedModel),
    authored: &Authored,
    groups: &[Group],
    (at, depth): (Matrix, usize),
    notes: &mut Vec<String>,
) -> Result<Vec<(Piece, Matrix)>, String> {
    let mode = model.render_model.as_ref().ok_or("the hlmt names no render model")?.id;
    let mut pickable = Pickable::read(map, files, mode)?;
    let (chosen, objects) = drawn(groups);
    let shown = model.variant.index();
    let mut picks = Vec::new();
    for region in pickable.regions() {
        let pick = match chosen.iter().find(|(r, _)| *r == region.name) {
            Some((_, p)) => Some(p.clone()),
            None => authored.picked(shown, &region.name),
        };
        match pick {
            // A region the variant leaves out draws its first permutation.
            None => {}
            Some(Some(p)) if !region.permutations.contains(&p) => {
                notes.push(format!("{}: the render model has no permutation {p}, so its first is drawn", region.name));
            }
            Some(p) => picks.push((region.name.clone(), p)),
        }
    }
    let body = pickable.piece(map, files, object, &picks)?;
    with_children(map, ctx, files, body, objects, (at, depth), notes)
}

/// An object in its chosen variant, including the children placed at that
/// variant's markers. The body's ordinary preview keeps its own region picks.
pub(crate) fn object_at_rest<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    object: TagId,
    variant: Option<&str>,
    notes: &mut Vec<String>,
) -> Result<Vec<(Piece, Matrix)>, String> {
    let body = preview::object(map, ctx, files, object, variant)?;
    let (_, model) = scenario_edit::object_collision::resolve(ctx, object)?;
    let model = model.ok_or("the object names no model")?;
    let model = match variant {
        Some(name) => {
            let id = preview::string_id(ctx, name).ok_or_else(|| format!("the model has no variant {name:?}"))?;
            ctx.resolve_model(model.id, id).map_err(|why| why.to_string())?
        }
        None => model,
    };
    let children: Vec<_> = model.objects.into_iter().map(|o| Attached {
        marker: o.parent_marker,
        child_marker: o.child_marker,
        object: o.object,
        name: ctx.catalog.get(o.object).and_then(|tag| tag.name.clone()).unwrap_or_else(|| tag_id(o.object)),
    }).collect();
    with_children(map, ctx, files, body, &children, (Matrix::IDENTITY, 0), notes)
}

fn with_children<'a, R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    body: Piece,
    objects: impl IntoIterator<Item = &'a Attached>,
    (at, depth): (Matrix, usize),
    notes: &mut Vec<String>,
) -> Result<Vec<(Piece, Matrix)>, String> {
    let mut objects = objects.into_iter().peekable();
    let mut out = vec![(body, at)];
    if objects.peek().is_none() {
        return Ok(out);
    }
    let markers = preview::markers(ctx, out[0].0.mode)?;
    for o in objects {
        match child(map, ctx, files, o, &out[0].0, &markers, (at, depth), notes) {
            Ok(pieces) => out.extend(pieces),
            Err(why) => notes.push(format!("{} is not drawn: {why}", leaf(&o.name))),
        }
    }
    Ok(out)
}

/// The child object `o` of `parent`, and its own.
#[allow(clippy::too_many_arguments)]
fn child<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    o: &Attached,
    parent: &Piece,
    markers: &[preview::ModelMarker],
    (at, depth): (Matrix, usize),
    notes: &mut Vec<String>,
) -> Result<Vec<(Piece, Matrix)>, String> {
    if depth >= DEPTH {
        return Err(format!("it is {DEPTH} objects down"));
    }
    let mut place = at;
    if !o.marker.is_empty() {
        let marker = markers
            .iter()
            .find(|m| m.name == o.marker)
            .ok_or_else(|| format!("the render model has no marker {:?}", o.marker))?;
        place = at.compose(&preview::marker_frame(parent, marker));
    }
    hung(map, ctx, files, o.object, &o.child_marker, (place, depth + 1), notes)
}

/// `object`, and what it carries itself, hung by its own marker
/// `child_marker` (empty: its origin) on `at`, each piece with its place.
/// `depth` is how many objects down it is.
pub(crate) fn hung<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    object: TagId,
    child_marker: &str,
    (at, depth): (Matrix, usize),
    notes: &mut Vec<String>,
) -> Result<Vec<(Piece, Matrix)>, String> {
    let mut place = at;
    let (definition, model) = scenario_edit::object_collision::resolve(ctx, object)?;
    let model = model.ok_or("it names no model")?;
    if !child_marker.is_empty() {
        let mode = model.render_model.as_ref().ok_or("its hlmt names no render model")?.id;
        let own = preview::markers(ctx, mode)?;
        let marker = own
            .iter()
            .find(|m| m.name == child_marker)
            .ok_or_else(|| format!("its render model has no marker {child_marker:?}"))?;
        let piece = preview::render_model(map, files, mode)?;
        place = place.compose(&invert(&preview::marker_frame(&piece, marker)));
    }
    let authored = authored(ctx, model.id)?;
    let groups = authored.groups(model.variant.index());
    draw(map, ctx, files, (definition, &model), &authored, &groups, (place, depth), notes)
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
