//! What uses a look: the things that start with it, the ones the level has
//! in it, the squads, spawners and characters that give it
//! (docs/apps/studio/design/model.md, "Looks"). A look is named by its
//! name everywhere, so each says so in a name of its own; where the name is
//! empty, the thing wears the one it starts with.
use std::collections::BTreeSet;
use std::sync::Arc;

use map::{FourCC, TagId};
use scenario_edit::BlockKind;
use serde_json::{Value, json};
use tags::registry::{Field, Kind, Layout};

use super::Setup;
use crate::app::App;
use crate::app::edit_lines;
use crate::app::tag_doc::{Access, TagDoc};
use crate::fields::reference::datum;

/// The lists of the level whose things can be placed in a look.
const PLACED: [BlockKind; 6] = [
    BlockKind::Vehicles,
    BlockKind::Scenery,
    BlockKind::Crates,
    BlockKind::Weapons,
    BlockKind::Equipment,
    BlockKind::Machines,
];
/// Where a placement names its look, in the lists that do.
const NAMES: [BlockKind; 3] = [BlockKind::Vehicles, BlockKind::Scenery, BlockKind::Crates];
const NAME_AT: usize = 0x34;

/// How a look is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// The thing starts with it where nothing says another.
    Starts,
    /// The level has the thing in it.
    Placed,
    /// A squad of the level comes in it, or drives it.
    Squad,
    /// A spawner gives the thing in it.
    Given,
    /// A character wears it.
    Worn,
    /// The thing has colours for it alone.
    Colours,
}

impl How {
    pub fn words(self) -> &'static str {
        match self {
            Self::Starts => "starts with it",
            Self::Placed => "on the level, wearing it",
            Self::Squad => "a squad of the level",
            Self::Given => "gives a thing in it",
            Self::Worn => "a character that wears it",
            Self::Colours => "has colours for it",
        }
    }
}

/// One thing that uses a look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookUse {
    pub how: How,
    /// The tag it is about: the thing, or what gives it.
    pub tag: TagId,
    /// What it is called: a tag, or a squad.
    pub name: String,
    /// How many times.
    pub times: usize,
}

impl LookUse {
    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "how": self.how.words(), "times": self.times })
    }
}

/// An element of a tag, read by its fields' names.
struct Row<'a> {
    doc: &'a TagDoc,
    tag: TagId,
    at: u32,
    layout: Arc<Layout>,
}

impl<'a> Row<'a> {
    fn of(doc: &'a TagDoc, tag: TagId) -> Option<Self> {
        let (at, layout) = (doc.tag(tag)?.address, doc.layout(tag)?.clone());
        (layout.size <= doc.tag(tag)?.size).then_some(Self { doc, tag, at, layout })
    }

    fn field(&self, name: &str) -> Option<&Field> {
        self.layout.fields.iter().find(|f| f.name == name)
    }

    fn bytes(&self, name: &str, len: u32) -> Option<Vec<u8>> {
        self.doc.read(self.tag, self.at + self.field(name)?.offset, len)
    }

    fn list(&self, name: &str) -> Vec<Self> {
        let Some(f) = self.field(name) else { return Vec::new() };
        let Kind::Block(child) = &f.kind else { return Vec::new() };
        let Some((n, first)) = self.doc.block(self.tag, self.at + f.offset, child) else { return Vec::new() };
        (0..n).map(|i| Self { doc: self.doc, tag: self.tag, at: first + i * child.size, layout: child.clone() }).collect()
    }

    /// The name in `field`, `None` when it is empty.
    fn text(&self, field: &str) -> Option<&'a str> {
        let id = u32::from_le_bytes(self.bytes(field, 4)?.try_into().ok()?);
        self.doc.string(id).filter(|s| !s.is_empty())
    }

    fn index(&self, field: &str) -> Option<usize> {
        let n = i16::from_le_bytes(self.bytes(field, 2)?.try_into().ok()?);
        usize::try_from(n).ok()
    }

    fn named(&self, field: &str) -> Option<TagId> {
        let kind = &self.field(field)?.kind;
        datum(kind, &self.bytes(field, 8)?).map(TagId).filter(|id| self.doc.tag(*id).is_some())
    }

    /// The name in the 32 bytes of `field`.
    fn chars(&self, field: &str) -> Option<String> {
        let b = self.bytes(field, 32)?;
        let end = b.iter().position(|c| *c == 0).unwrap_or(b.len());
        Some(String::from_utf8_lossy(&b[..end]).into_owned()).filter(|s| !s.is_empty())
    }
}

/// A look, and the things that can wear it.
struct Look<'a> {
    name: &'a str,
    /// The things made with the model.
    things: BTreeSet<TagId>,
    /// Those of them that start with the look.
    starts: BTreeSet<TagId>,
}

impl<'a> Look<'a> {
    /// Look `index` of `setup`'s model.
    fn of(doc: &TagDoc, setup: &'a Setup, index: usize) -> Option<Self> {
        let (hlmt, look) = (setup.target.hlmt?, setup.variants.get(index)?);
        let mut out = Self { name: &look.name, things: BTreeSet::new(), starts: BTreeSet::new() };
        for t in doc.tags() {
            let Some(thing) = Row::of(doc, t.id).filter(|r| r.field("default_variant").is_some()) else { continue };
            if thing.named("model") != Some(hlmt) {
                continue;
            }
            out.things.insert(t.id);
            if thing.text("default_variant").map_or(index == 0, |n| n == look.name) {
                out.starts.insert(t.id);
            }
        }
        Some(out)
    }

    /// Whether `thing` is in the look where `named` says which.
    fn on(&self, thing: TagId, named: Option<&str>) -> bool {
        match named {
            Some(n) => n == self.name && self.things.contains(&thing),
            None => self.starts.contains(&thing),
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The looks of `object`'s model, and which of them its own tag gives
    /// it: the first when it names none.
    pub(crate) fn object_looks(&self, object: TagId) -> Option<crate::app::pose_worn::Looks> {
        let doc = self.shown_tags();
        let thing = Row::of(doc, object)?;
        let names: Vec<String> = Row::of(doc, thing.named("model")?)?.list("variants").iter()
            .filter_map(|look| look.text("name")).map(str::to_owned).collect();
        let own = thing.text("default_variant").and_then(|own| names.iter().position(|name| name == own)).unwrap_or(0);
        Some(crate::app::pose_worn::Looks { names, own })
    }

    /// What of the open level is in `look`: its list, its place in it, and
    /// the thing.
    fn placed_in(&self, look: &Look<'_>) -> Vec<(BlockKind, usize, TagId)> {
        let Some(s) = self.session.scenario() else { return Vec::new() };
        let mut out = Vec::new();
        for kind in PLACED {
            let block = s.block(kind);
            for i in 0..block.len() {
                let Some(thing) = s.object_tag(kind, i).map(|t| t.id) else { continue };
                let name = block.entry(i).filter(|_| NAMES.contains(&kind)).and_then(|e| e.get(NAME_AT..NAME_AT + 4));
                let name = name.map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                let name = name.and_then(|id| self.tags.string(id)).filter(|n| !n.is_empty());
                if look.on(thing, name) {
                    out.push((kind, i, thing));
                }
            }
        }
        out
    }

    /// The things like `setup`'s that the open level has in look `index`.
    pub(crate) fn placed_in_look(&self, setup: &Setup, index: usize) -> Vec<(BlockKind, usize)> {
        let Some(look) = Look::of(&self.tags, setup, index) else { return Vec::new() };
        let all = self.placed_in(&look).into_iter();
        all.filter(|(_, _, thing)| *thing == setup.target.tag).map(|(kind, i, _)| (kind, i)).collect()
    }

    /// The things of the open level whose own field says that they start
    /// with look `index` of `setup`'s model, and that can be told another.
    pub(super) fn naming_look(&self, setup: &Setup, index: usize) -> Vec<TagId> {
        let doc = &self.tags;
        let Some(look) = Look::of(doc, setup, index) else { return Vec::new() };
        let says = |id: &TagId| Row::of(doc, *id).is_some_and(|r| r.text("default_variant").is_some());
        let open = |id: &TagId| doc.tag(*id).is_some_and(|t| t.access == Access::Edit);
        look.starts.iter().copied().filter(|id| says(id) && open(id)).collect()
    }

    /// Everything of the open level that uses look `index` of `setup`'s
    /// model. The level's scripts are not read.
    pub fn look_uses(&self, setup: &Setup, index: usize) -> Vec<LookUse> {
        let doc = &self.tags;
        let Some(look) = Look::of(doc, setup, index) else { return Vec::new() };
        let called = |id: TagId| edit_lines::tag_ref(doc, id).unwrap_or_else(|| format!("{:#010x}", id.0));
        let mut out: Vec<LookUse> = Vec::new();
        let mut add = |how: How, tag: TagId, name: String| match out.iter().position(|u| u.how == how && u.tag == tag && u.name == name) {
            Some(n) => out[n].times += 1,
            None => out.push(LookUse { how, tag, name, times: 1 }),
        };
        for id in &look.starts {
            add(How::Starts, *id, called(*id));
        }
        for (_, _, thing) in self.placed_in(&look) {
            add(How::Placed, thing, called(thing));
        }
        let mut wearers = BTreeSet::new();
        for t in doc.tags() {
            let group = &t.group.0;
            let Some(row) = Row::of(doc, t.id) else { continue };
            if matches!(group, b"itmc" | b"vehc") {
                let gives = |e: &Row| e.named("object").is_some_and(|o| look.on(o, e.text("variant")));
                if row.list("entries").iter().any(gives) {
                    add(How::Given, t.id, called(t.id));
                }
            } else if group == b"char" {
                let Some(unit) = row.named("unit") else { continue };
                let wears = row.list("variants");
                if wears.iter().any(|v| look.on(unit, v.text("variant_name"))) || (wears.is_empty() && look.on(unit, None)) {
                    add(How::Worn, t.id, called(t.id));
                }
                if look.things.contains(&unit) {
                    wearers.insert(t.id);
                }
            } else if look.things.contains(&t.id) {
                let colours = row.list("change_colors").iter().any(|c| c.list("initial_permutations").iter().any(|p| p.text("variant_name") == Some(look.name)));
                if colours {
                    add(How::Colours, t.id, called(t.id));
                }
            }
        }
        let level = doc.tags().iter().find(|t| t.group == FourCC(*b"scnr"));
        let Some(level) = level.and_then(|t| Row::of(doc, t.id)) else { return out };
        let palette = |list: &str, field: &str| level.list(list).iter().map(|e| e.named(field)).collect::<Vec<_>>();
        // The World places no characters, so the level's own list has them.
        let bodies = palette("bipeds_palette", "object");
        for b in level.list("bipeds") {
            let thing = b.index("palette_index").and_then(|i| *bodies.get(i)?);
            if let Some(thing) = thing.filter(|t| look.on(*t, b.text("variant"))) {
                add(How::Placed, thing, called(thing));
            }
        }
        let (vehicles, characters) = (palette("vehicles_palette", "object"), palette("character_palette", "character"));
        for (n, squad) in level.list("squads").iter().enumerate() {
            let (drives, is) = (squad.index("vehicle"), squad.index("character"));
            let named = squad.text("vehicle_variant");
            let vehicle = |i: Option<usize>, named: Option<&str>| i.and_then(|i| *vehicles.get(i)?).is_some_and(|v| look.on(v, named));
            let starts = squad.list("starting_locations");
            let seat = |s: &Row| {
                let wears = s.index("character").or(is).and_then(|i| *characters.get(i)?).is_some_and(|c| wearers.contains(&c));
                let v = s.index("vehicle");
                (wears && s.text("actor_variant") == Some(look.name)) || (v.is_some() && vehicle(v, s.text("vehicle_variant").or(named)))
            };
            if vehicle(drives, named) || starts.iter().any(seat) {
                let name = squad.chars("name").unwrap_or_else(|| format!("squad {}", n + 1));
                add(How::Squad, level.tag, name);
            }
        }
        out.sort_by(|a, b| (a.how, &a.name).cmp(&(b.how, &b.name)));
        out
    }
}
