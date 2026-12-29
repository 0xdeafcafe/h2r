//! The Scenario lens's placement power tools (docs/apps/studio/editor-scenario.md,
//! "Scatter" and "Launchers"): their state, the live preview and the
//! writes. The points and the arc are `viewport::scatter` and
//! `viewport::launch`; the window's sections are `ui::place_tools`, the
//! viewport's drawing and pointer `viewport::place_tools`, and
//! `place.scatter` and `place.launcher` call the same functions here.
//!
//! - **Scatter** adds every point as one undo step: one command of adds,
//!   each entry's palette item, turn and scale set in the same command. A
//!   brush (`viewport::brush`) lays several items the same way, and
//!   [`super::brush_tool`] is the one painted on the level.
//! - **Launcher** turns the selected launcher so its push points along the
//!   solved launch (one scenario undo step) and writes the speed into the
//!   phantom type its physics model's materials name
//!   (`phmo` `phantom_types[i].direction_max_velocity`, one tag undo step).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ::tags::decal_rows;
use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use map::TagId;
use scenario_edit::edit::{Command, Op, SetField};
use scenario_edit::geometry::{self, Marker, Vec3};
use scenario_edit::{BlockKind, Role, Value};

use super::App;
use super::brush_tool::BrushTool;
use super::fx;
use super::rocks::Rocks;
use super::tag_api;
use super::tag_doc::{TagAction, TagWrite};
use crate::viewport::brush::{self, Brush, Keep, Pool, Water};
use crate::viewport::desk::{Desk, DeskMut};
use crate::viewport::launch::{self, Axis, Clearance, Launch};
use crate::viewport::scatter::{self, Amount, Point, Region, Scatter, Spec};

/// The most room a brush leaves a decal, world units, whatever its tag says.
const MAX_DECAL: f32 = 10.0;

/// What a scatter places: a block and its palette entry, or a copy of an
/// entry (`like`, which a block with no palette needs: netgame and
/// starting equipment, starting locations). With `tag`, a tag no palette
/// lists yet: the scatter adds its entry, at `palette`. The `tag` of a
/// decorator set lays plants, which go in no block (`super::plants`), nor
/// does a `rock` (`super::rocks`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub block: BlockKind,
    pub palette: Option<usize>,
    pub like: Option<usize>,
    pub tag: Option<TagId>,
    /// One of the rocks on the brush or laid.
    pub rock: Option<usize>,
}

impl Default for Item {
    fn default() -> Self {
        Self { block: BlockKind::Scenery, palette: Some(0), like: None, tag: None, rock: None }
    }
}

/// The kinds of area the Scatter section offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AreaKind {
    /// Drag a box on the level.
    #[default]
    Box,
    /// Drag a circle out from its centre.
    Circle,
    /// A trigger volume's box.
    Volume,
    /// A netgame flag's area.
    Flag,
    /// Paint along a drag.
    Brush,
}

impl AreaKind {
    pub const ALL: [AreaKind; 5] =
        [AreaKind::Box, AreaKind::Circle, AreaKind::Volume, AreaKind::Flag, AreaKind::Brush];
    pub fn label(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Circle => "Circle",
            Self::Volume => "Volume",
            Self::Flag => "Flag area",
            Self::Brush => "Brush",
        }
    }
}

/// The Scatter section's settings and its preview.
#[derive(Clone, Debug)]
pub struct ScatterTool {
    /// The viewport draws the area and the points, and a drag draws the
    /// area.
    pub armed: bool,
    pub item: Item,
    pub kind: AreaKind,
    pub region: Option<Region>,
    /// The trigger volume or netgame flag a [`AreaKind::Volume`] or
    /// [`AreaKind::Flag`] area is.
    pub source: usize,
    pub count: usize,
    pub by_density: bool,
    pub density: f32,
    /// Everything but the amount, which [`ScatterTool::spec`] fills in.
    pub spec: Spec,
    /// Where a drag on the level started.
    pub drawing: Option<Vec3>,
    pub brush: BrushTool,
    /// The inputs the preview was made from, and the points.
    preview: Option<(PreviewKey, Scatter)>,
}

impl Default for ScatterTool {
    fn default() -> Self {
        Self {
            armed: false,
            item: Item::default(),
            kind: AreaKind::Box,
            region: None,
            source: 0,
            count: 20,
            by_density: false,
            density: 2.0,
            spec: Spec::default(),
            drawing: None,
            brush: BrushTool::default(),
            preview: None,
        }
    }
}

impl ScatterTool {
    /// The settings with the amount the section shows. A brush lays by
    /// density: how far it will be drawn is not known when it starts.
    pub fn spec(&self) -> Spec {
        let by_density = self.by_density || self.kind == AreaKind::Brush;
        let amount = if by_density { Amount::Density(self.density) } else { Amount::Count(self.count) };
        Spec { amount, ..self.spec }
    }

    /// Whether a drag on the level paints.
    pub fn brushing(&self) -> bool {
        self.armed && self.kind == AreaKind::Brush
    }

    /// The preview as last made, without making it ([`DeskMut::scatter_preview`]
    /// does): what the world marks read.
    pub fn preview_made(&self) -> Option<&Scatter> {
        self.preview.as_ref().map(|(_, s)| s)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PreviewKey {
    spec: Spec,
    region: Region,
    world: u64,
    placements: u64,
}

/// The Launcher section's state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LauncherTool {
    /// The launcher the target is for: the arc shows while it is the
    /// selected placement.
    pub of: Option<(BlockKind, usize)>,
    /// A click on the level sets the target.
    pub picking: bool,
    pub target: Option<Vec3>,
    /// The apex's height over the higher end (`None`: the default).
    pub apex: Option<f32>,
    pub axis: Axis,
    /// A drag of the landing marker or the apex handle.
    pub dragging: Option<Handle>,
}

/// The arc's handles in the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Landing,
    Apex,
}

/// The tools' state, one set for the Level viewport.
#[derive(Clone, Debug, Default)]
pub struct PlaceTools {
    pub scatter: ScatterTool,
    pub launcher: LauncherTool,
    /// The rocks laid that wait to be built into the level.
    pub rocks: Rocks,
    /// The tags (`<group>:<path>`) of what was laid, a rock by its id in the
    /// palettes, until [`App::brush_laid`] keeps them as the last placed.
    pub(super) laid: Vec<String>,
    /// The decorator sets (`DECR:<path>`) whose plants the World's picture
    /// shows where they are laid: no dot stands for one of theirs.
    pub(crate) plants_drawn: BTreeSet<String>,
}

impl PlaceTools {
    /// Another level is about to be shown: the area and the target are places
    /// in this one.
    #[cfg(feature = "native")]
    pub(super) fn level_left(&mut self) {
        (self.scatter.region, self.scatter.drawing) = (None, None);
        self.launcher = LauncherTool::default();
    }

    /// The launcher whose arc shows: the one the target is for, while it
    /// is selected.
    pub fn shown_launcher(&self, selected: Option<(BlockKind, usize)>) -> Option<(BlockKind, usize)> {
        self.launcher.of.filter(|_| self.launcher.target.is_some() && self.launcher.of == selected)
    }
}

/// One phantom type of a launcher's physics model.
#[derive(Clone, Debug, PartialEq)]
pub struct Phantom {
    pub index: usize,
    /// Whether a material names it (a shape of the model is that phantom).
    pub used: bool,
    pub direction_acceleration: Option<f32>,
    pub direction_max_velocity: Option<f32>,
}

/// A launcher placement and what of it can be written.
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherInfo {
    pub block: BlockKind,
    pub index: usize,
    pub position: Vec3,
    pub ypr: Vec3,
    pub object: Option<TagId>,
    pub phmo: Option<TagId>,
    /// `group:name` of the physics model.
    pub phmo_name: Option<String>,
    pub phantoms: Vec<Phantom>,
    /// Other placements whose object has the same physics model: they
    /// share its speed.
    pub shared: usize,
}

impl LauncherInfo {
    /// The phantom type the speed goes in: the used one with the most
    /// direction speed, else the first used, else none.
    pub fn phantom(&self) -> Option<&Phantom> {
        let used = self.phantoms.iter().filter(|p| p.used);
        used.clone()
            .filter(|p| p.direction_max_velocity.is_some())
            .max_by(|a, b| a.direction_max_velocity.unwrap_or(0.0).total_cmp(&b.direction_max_velocity.unwrap_or(0.0)))
            .or_else(|| used.clone().next())
    }

    /// Why the speed cannot be written, if it cannot.
    pub fn speed_refusal(&self) -> Option<&'static str> {
        if self.phmo.is_none() {
            Some("its object has no physics model: ick turns it, and the speed is the object's own")
        } else if self.phantom().is_none() {
            Some("its physics model names no phantom type: ick turns it, and nothing in it pushes")
        } else {
            None
        }
    }
}

/// A solved launch for a launcher: the arc, what it meets and the turn
/// that points the launcher along it.
#[derive(Clone, Debug, PartialEq)]
pub struct LauncherPlan {
    pub launch: Launch,
    pub path: Vec<Vec3>,
    pub clearance: Clearance,
    pub axis: Axis,
    pub ypr: Vec3,
}

/// What a launcher write changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LauncherWritten {
    pub rotation: bool,
    pub speed: bool,
    /// Why the speed was not written.
    pub why: Option<String>,
    /// A note on the phantom's acceleration.
    pub warning: Option<String>,
}

impl Desk<'_> {
    /// The other placements' positions, which a scatter keeps clear of, and
    /// those of the rocks that wait.
    pub(crate) fn placement_points(&self) -> Vec<Vec3> {
        let placed = self.session.markers().iter().map(|m| m.position);
        placed.chain(self.place_tools.rocks.marks().map(|(at, _)| at)).collect()
    }

    /// The points a scatter makes over `region` on the open level.
    pub(crate) fn scatter_points(&self, spec: &Spec, region: &Region) -> Scatter {
        scatter::scatter(spec, region, self.session.world().0, &self.placement_points())
    }

    /// Solve a launch from a launcher at `position` facing `yaw` to
    /// `target` (apex over the higher end, `None` the default) and check
    /// the arc against the level.
    pub(crate) fn launcher_plan(
        &self,
        position: Vec3,
        yaw: f32,
        target: Vec3,
        apex: Option<f32>,
        axis: Axis,
        gravity: f32,
    ) -> Result<LauncherPlan, String> {
        let world = self.session.world().0;
        let from = launch::launch_point(world, position);
        let launch = launch::solve(from, target, apex, gravity)?;
        let path = launch::path(&launch);
        let clearance = launch::clearance(&path, world, target);
        let ypr = launch::aim(launch.dir, axis, yaw);
        Ok(LauncherPlan { launch, path, clearance, axis, ypr })
    }

    /// Why `item` cannot be scattered, if it cannot.
    pub(crate) fn scatter_item_refusal(&self, item: &Item) -> Option<String> {
        let s = self.session.scenario()?;
        if self.plant_set(item).is_some() || self.place_tools.rock_of(item).is_some() {
            return None;
        }
        let block = s.block(item.block);
        if let Some(i) = item.like
            && i >= block.len()
        {
            return Some(format!("{} has {} entries; no entry {i} to copy", item.block.name(), block.len()));
        }
        let def = scenario_edit::layout::block(item.block);
        if def.role(Role::Position).is_none() {
            return Some(format!("{} entries have no position", item.block.name()));
        }
        if let Some(id) = item.tag {
            return s.palette_slot(id).is_none().then(|| "the open level holds no such object".to_owned());
        }
        match (item.like, item.palette, def.role(Role::PaletteIndex)) {
            (None, Some(p), Some(_)) if p >= block.palette.len() => {
                Some(format!("{}'s palette has {} items; no item {p}", item.block.name(), block.palette.len()))
            }
            (None, _, None) => Some(format!("{} has no palette: give `like`, an entry to copy", item.block.name())),
            _ => None,
        }
    }

    /// The points `brush` makes over `region` on the open level.
    pub(crate) fn brush_points(&self, spec: &Spec, brush: &Brush, region: &Region) -> Scatter {
        brush::lay(spec, brush, region, self.session.world().0, &self.placement_points())
    }

    /// The tag `item` places (`<group>:<path>`), where a palette says it.
    pub(crate) fn item_tag(&self, item: &Item) -> Option<String> {
        let listed = || self.session.scenario()?.block(item.block).palette.get(item.palette?).map(|r| r.id);
        let id = item.tag.or_else(listed)?;
        if let Some(tag) = self.tags.tag(id) {
            return Some(key_text(&TagKey::new(tag.group, &tag.name)));
        }
        // One of another map, which the open one does not hold.
        let tag = self.session.scenario()?.tags.get(&id)?;
        Some(key_text(&TagKey::new(tag.group, tag.name.as_deref()?)))
    }

    /// How far across the floor `item` reaches from where it is placed, at
    /// its own size: half the wider side of its model's box, 0 with none.
    pub(crate) fn brush_radius(&self, item: &Item) -> f32 {
        if let Some(rock) = self.place_tools.rock_of(item) {
            return self.place_tools.rocks.radius(rock);
        }
        let object = item.tag.or_else(|| {
            let block = self.session.scenario()?.block(item.block);
            match item.like {
                Some(like) => self.session.markers().iter().find(|m| (m.block, m.index) == (item.block, like))?.object,
                None => Some(block.palette.get(item.palette?)?.id),
            }
        });
        let marker = |object| Marker {
            block: item.block,
            index: usize::MAX,
            position: [0.0; 3],
            axes: geometry::rotation([0.0; 3]),
            scale: 1.0,
            object: Some(object),
        };
        if item.block == BlockKind::Decals {
            return match object.map(|object| fx::read(self.tags, object)) {
                Some(Ok(fx::Read::Decal(d))) => d.radius[0].max(d.radius[1]).clamp(0.0, MAX_DECAL),
                _ => 0.0,
            };
        }
        object
            .and_then(|object| self.session.placement_bounds(&marker(object)))
            .filter(|b| !b.is_empty())
            .map_or(0.0, |b| (b.max[0] - b.min[0]).max(b.max[1] - b.min[1]) / 2.0)
    }
}

impl DeskMut<'_> {
    /// The Scatter section's preview, made again when its inputs change.
    pub(crate) fn scatter_preview(&mut self) -> Option<&Scatter> {
        let tool = &self.place_tools.scatter;
        let region = tool.region.clone()?;
        let key = PreviewKey {
            spec: tool.spec(),
            region,
            world: self.session.world_rev(),
            placements: self.session.placement_rev(),
        };
        if self.place_tools.scatter.preview.as_ref().is_none_or(|(k, _)| *k != key) {
            let points = self.read().scatter_points(&key.spec, &key.region);
            self.place_tools.scatter.preview = Some((key, points));
        }
        self.place_tools.scatter.preview.as_ref().map(|(_, s)| s)
    }

    /// Add one entry at each point as one undo step, each turned and (for a
    /// block with a scale) scaled as its point says, and select them. `which`
    /// says for each point which of `items` stands there
    /// ([`Scatter::pieces`]). Returns each point's new entry, less the
    /// plants and the rocks, which have none. The rocks wait to be built in
    /// (`super::rocks`) and are a step of their own, after the rest.
    pub(crate) fn brush_commit(
        &mut self,
        items: &[Item],
        points: &[Point],
        which: &[usize],
    ) -> Result<Vec<(BlockKind, usize)>, String> {
        if points.is_empty() {
            return Err("no points to place: draw or pick an area with ground in it".into());
        }
        let laid: Vec<(usize, Item, &Point)> = which
            .iter()
            .zip(points)
            .map(|(i, p)| Some((*i, *items.get(*i)?, p)))
            .collect::<Option<_>>()
            .filter(|laid: &Vec<_>| laid.len() == points.len())
            .ok_or("each point needs one of the items")?;
        let s = self.session.scenario().ok_or("no level is open")?;
        let (rocks, laid): (Vec<_>, Vec<_>) = laid.into_iter().partition(|(_, item, _)| self.place_tools.rock_of(item).is_some());
        let rocks: Vec<(usize, Point)> = rocks.into_iter().filter_map(|(_, item, p)| Some((item.rock?, *p))).collect();
        if let Some(why) = self.place_tools.rocks.full(rocks.len()) {
            return Err(why);
        }
        if laid.is_empty() {
            self.rocks_lay(&rocks);
            return Ok(Vec::new());
        }
        let sets: Vec<Option<String>> = items.iter().map(|item| self.read().plant_set(item)).collect();
        let (plants, laid): (Vec<_>, Vec<_>) = laid.into_iter().partition(|(i, ..)| sets[*i].is_some());
        let plants: Vec<(String, Point)> =
            plants.into_iter().filter_map(|(i, _, p)| Some((sets[i].clone()?, *p))).collect();
        let mut used: BTreeMap<usize, Item> = BTreeMap::new();
        let mut more: BTreeMap<BlockKind, usize> = BTreeMap::new();
        for (i, item, _) in &laid {
            used.insert(*i, *item);
            *more.entry(item.block).or_default() += 1;
        }
        for item in used.values() {
            if let Some(why) = self.read().scatter_item_refusal(item) {
                return Err(why);
            }
        }
        for (block, n) in &more {
            let after = s.block(*block).len() + n;
            let growth = self.session.add_refusal(*block).or_else(|| self.session.kind_growth_refusal(*block, after));
            if let Some(why) = growth {
                return Err(why.into());
            }
            if let Some(max) = scenario_edit::layout::block(*block).max_count.filter(|m| after > *m) {
                return Err(format!("{} would hold {after} entries, past the engine's {max}", block.name()));
            }
        }
        // A tag no palette lists yet gets its entry in the same step. Each
        // slot was read from the palette as it stands: a second new one of a
        // block goes after the first.
        let mut ops: Vec<Op> = Vec::new();
        let mut added: BTreeMap<BlockKind, usize> = BTreeMap::new();
        let mut slots: HashMap<TagId, Option<usize>> = HashMap::new();
        for id in used.values().filter_map(|item| item.tag) {
            if slots.contains_key(&id) {
                continue;
            }
            let Some(slot) = s.palette_slot(id) else { continue };
            if let Some(why) = self.session.palette_growth_refusal(&slot) {
                return Err(why.into());
            }
            let mut index = usize::try_from(slot.index).ok();
            if let Some(op) = slot.op() {
                let before = added.entry(slot.kind).or_default();
                index = index.map(|i| i + *before);
                *before += 1;
                ops.push(op);
            }
            slots.insert(id, index);
        }
        // The object rows of one command would all get the same free ID.
        let mut ids = s.object_ids();
        let mut next: BTreeMap<BlockKind, usize> = more.keys().map(|b| (*b, s.block(*b).len())).collect();
        let mut placed = Vec::with_capacity(laid.len());
        for (_, item, p) in laid {
            let def = scenario_edit::layout::block(item.block);
            let palette = match item.tag.and_then(|id| slots.get(&id)) {
                Some(slot) => *slot,
                None => item.palette,
            };
            let at = next.get(&item.block).copied().unwrap_or_default();
            next.insert(item.block, at + 1);
            let mut entry = s.new_entry(item.block, item.like, Some(p.at)).map_err(|e| e.to_string())?;
            // A copy is never named: two placements never share a name.
            if let Some(f) = def.field("name index") {
                let o = f.offset as usize;
                entry[o..o + 2].copy_from_slice(&(-1i16).to_le_bytes());
            }
            if def.object_type.is_some() {
                ids.give(&mut entry).map_err(|e| e.to_string())?;
            }
            ops.push(Op::Add { block: item.block, entry });
            let set = |field: &'static str, value: Value| {
                Op::Set(SetField { block: item.block, index: at, field, value })
            };
            if item.like.is_none()
                && let (Some(palette), Some(f)) = (palette, def.role(Role::PaletteIndex))
            {
                ops.push(set(f.name, Value::Int(palette as i64)));
            }
            if let Some(f) = def.role(Role::Rotation) {
                ops.push(set(f.name, Value::Vec3(p.ypr)));
            } else if let Some(f) = def.role(Role::Facing) {
                ops.push(set(f.name, Value::Float(p.ypr[0])));
            }
            if item.block == BlockKind::Decals {
                let turn = decal_rows::turn_onto(p.normal);
                for (field, byte) in ["yaw", "pitch"].into_iter().zip(turn) {
                    ops.push(set(field, Value::Int(i64::from(byte as u8))));
                }
            }
            if p.scale != 1.0
                && let Some(f) = def.role(Role::Scale)
            {
                ops.push(set(f.name, Value::Float(p.scale)));
            }
            placed.push((item.block, at));
        }
        if !plants.is_empty() {
            ops.push(Op::Plants(self.plants_with(&plants)?));
        }
        let n = placed.len();
        let what = match (placed.first(), more.len()) {
            (Some((block, _)), 1) => block.name(),
            _ => "placements",
        };
        let both = match (n, plants.len()) {
            (n, 0) => format!("{n} {what}"),
            (0, p) => format!("{p} plants"),
            (n, p) => format!("{n} {what} and {p} plants"),
        };
        self.session
            .apply(Command { label: format!("scatter {both}"), ops, merge: None })
            .map_err(|e| e.to_string())?;
        self.session.select_many(placed.clone());
        self.info(match placed.as_slice() {
            [(_, first), .., (_, last)] if more.len() == 1 && plants.is_empty() => {
                format!("scattered {both} ({first} to {last})")
            }
            _ => format!("scattered {both}"),
        });
        // A copy of an entry goes by no tag: it is not one of the palettes'.
        let mut tags: Vec<String> =
            used.values().filter(|item| item.like.is_none()).filter_map(|item| self.read().item_tag(item)).collect();
        tags.extend(sets.into_iter().enumerate().filter(|(i, _)| which.contains(i)).filter_map(|(_, set)| set));
        self.place_tools.laid.extend(tags);
        self.rocks_lay(&rocks);
        Ok(placed)
    }

    /// What a brush keeps clear of on the open level: `clear` round every
    /// spawn, flag and netgame weapon, and beside every path of the Path
    /// tool.
    pub(crate) fn brush_keeps(&mut self, clear: f32) -> Vec<Keep> {
        self.paths_follow();
        let kept = |kind: BlockKind| {
            matches!(kind, BlockKind::StartingLocations | BlockKind::NetgameFlags | BlockKind::NetgameEquipment)
        };
        let markers = self.session.markers();
        let spots = markers.iter().filter(|m| kept(m.block)).map(|m| vec![m.position]);
        let paths = self.path_tool.placed().iter().map(|p| self.path_tool.line_of(p).to_vec());
        spots.chain(paths).map(|line| Keep { line, radius: clear }).collect()
    }

    /// The water a brush keeps out of: the open level's own and what the
    /// Water tool placed on it.
    pub(crate) fn brush_water(&mut self) -> Result<Water, String> {
        let mut water = Water::default();
        let own = self.session.water().map_err(|e| format!("the level's own water does not read: {e}"))?;
        if let Some(own) = own {
            water.pools.extend(own.open.iter().map(|o| Pool { rect: o.rect, height: o.height }));
            water.surfaces.clone_from(&own.surfaces);
        }
        water.pools.extend(self.placed_pools()?);
        Ok(water)
    }

    /// What the Water tool placed on the open level.
    pub(crate) fn placed_pools(&mut self) -> Result<Vec<Pool>, String> {
        // Where no water can be placed, none is.
        if self.water_target().is_err() {
            return Ok(Vec::new());
        }
        self.water_follow()?;
        Ok(self.water.doc().surfaces.iter().map(|s| Pool { rect: s.rect, height: s.height }).collect())
    }
}

impl App {
    /// Trigger volume `index`'s box as a scatter area.
    pub fn scatter_volume(&self, index: usize) -> Result<Region, String> {
        let volumes = self.session.volumes().ok_or("the map's trigger volumes did not read")?;
        let v = volumes
            .triggers
            .get(index)
            .ok_or_else(|| format!("no trigger volume {index} (the map has {})", volumes.triggers.len()))?;
        if !v.in_world() {
            return Err(format!("trigger volume {index} hangs from an object: its box is not in the world"));
        }
        v.frame.axes().ok_or_else(|| format!("trigger volume {index}'s box is degenerate"))?;
        Ok(Region::Volume(v.frame))
    }

    /// Netgame flag `index`'s area (its own, or its type's default) as a
    /// scatter area.
    pub fn scatter_flag(&self, index: usize) -> Result<Region, String> {
        let (centre, area, _) = self
            .session
            .editable_area(index)
            .ok_or_else(|| format!("netgame flag {index} has no area (none stored, and its type has no default)"))?;
        Ok(Region::Flag { centre, yaw: self.session.flag_yaw(index), area })
    }

    /// Add one entry of `item` at each point as one undo step, each
    /// turned and (for a block with a scale) scaled as its point says,
    /// and select them. Returns the new entries' indices.
    pub fn scatter_commit(&mut self, item: &Item, points: &[Point]) -> Result<Vec<usize>, String> {
        let placed = self.brush_commit(&[*item], points, &vec![0; points.len()])?;
        Ok(placed.into_iter().map(|(_, index)| index).collect())
    }

    /// [`Desk::scatter_item_refusal`].
    pub fn scatter_item_refusal(&self, item: &Item) -> Option<String> {
        self.desk().scatter_item_refusal(item)
    }

    /// [`DeskMut::brush_commit`], and what it laid joins the last placed.
    pub fn brush_commit(
        &mut self,
        items: &[Item],
        points: &[Point],
        which: &[usize],
    ) -> Result<Vec<(BlockKind, usize)>, String> {
        let placed = self.desk_mut().brush_commit(items, points, which);
        self.brush_laid();
        placed
    }

    /// Keep what the tools laid as the last placed things of the palettes.
    pub(crate) fn brush_laid(&mut self) {
        let laid = std::mem::take(&mut self.place_tools.laid);
        self.palette_placed(&laid);
    }

    /// The launcher at `block` `index`: where it is, its physics model and
    /// the phantom types in it.
    pub fn launcher_info(&mut self, block: BlockKind, index: usize) -> Result<LauncherInfo, String> {
        let s = self.session.scenario().ok_or("no level is open")?;
        if index >= s.block(block).len() {
            return Err(format!("{} has {} entries; no index {index}", block.name(), s.block(block).len()));
        }
        let object = s.object_tag(block, index).map(|r| r.id);
        let marker = self
            .session
            .markers()
            .iter()
            .find(|m| m.block == block && m.index == index)
            .copied()
            .ok_or_else(|| format!("{} {index} has no position", block.name()))?;
        let def = scenario_edit::layout::block(block);
        let ypr = match (def.role(Role::Rotation), def.role(Role::Facing)) {
            (Some(f), _) => s.get(block, index, f.name).ok().and_then(Value::as_vec3).unwrap_or([0.0; 3]),
            (None, Some(f)) => [s.get(block, index, f.name).ok().and_then(Value::as_f32).unwrap_or(0.0), 0.0, 0.0],
            _ => return Err(format!("{} entries cannot turn: they cannot aim a launch", block.name())),
        };
        let collisions = self.session.object_collisions();
        let phmo_of = |object: Option<TagId>| object.and_then(|o| collisions.and_then(|c| c.of(o)).and_then(|m| m.phmo));
        let phmo = phmo_of(object);
        let shared = phmo.map_or(0, |p| {
            self.session
                .markers()
                .iter()
                .filter(|m| !(m.block == block && m.index == index) && phmo_of(m.object) == Some(p))
                .count()
        });
        self.sync_tags();
        let mut phantoms = Vec::new();
        let mut phmo_name = None;
        if let Some(tag) = phmo {
            let doc = &self.tags;
            phmo_name = doc.tag(tag).map(|t| format!("{}:{}", tags::defs::fourcc_text(t.group), t.name));
            let read = |path: String| {
                tag_api::resolve(doc, tag, &path).ok().map(|(at, _, f)| tag_api::value(doc, tag, at, &f))
            };
            let mut used = Vec::new();
            for k in 0.. {
                let Some(v) = read(format!("materials[{k}].phantom_type")) else { break };
                if let Some(i) = v.as_i64().filter(|i| *i >= 0) {
                    used.push(i as usize);
                }
            }
            for i in 0.. {
                let Some(acc) = read(format!("phantom_types[{i}].direction_acceleration")) else { break };
                let max = read(format!("phantom_types[{i}].direction_max_velocity"));
                phantoms.push(Phantom {
                    index: i,
                    used: used.contains(&i),
                    direction_acceleration: acc.as_f64().map(|v| v as f32),
                    direction_max_velocity: max.and_then(|v| v.as_f64()).map(|v| v as f32),
                });
            }
        }
        Ok(LauncherInfo {
            block,
            index,
            position: marker.position,
            ypr,
            object,
            phmo,
            phmo_name,
            phantoms,
            shared,
        })
    }

    /// Write `plan` into the launcher: its turn (one scenario undo step)
    /// and, when its physics model has a phantom type, the speed (one tag
    /// undo step).
    pub fn launcher_write(&mut self, info: &LauncherInfo, plan: &LauncherPlan) -> Result<LauncherWritten, String> {
        let def = scenario_edit::layout::block(info.block);
        let op = match (def.role(Role::Rotation), def.role(Role::Facing)) {
            (Some(f), _) => Op::Set(SetField { block: info.block, index: info.index, field: f.name, value: Value::Vec3(plan.ypr) }),
            (None, Some(f)) => {
                Op::Set(SetField { block: info.block, index: info.index, field: f.name, value: Value::Float(plan.ypr[0]) })
            }
            _ => return Err(format!("{} entries cannot turn", info.block.name())),
        };
        self.session
            .apply(Command { label: "aim launcher".into(), ops: vec![op], merge: None })
            .map_err(|e| e.to_string())?;
        let mut out = LauncherWritten { rotation: true, ..LauncherWritten::default() };
        let (Some(tag), Some(phantom)) = (info.phmo, info.phantom().cloned()) else {
            out.why = info.speed_refusal().map(str::to_owned);
            return Ok(out);
        };
        if let Some(why) = self.edit_refusal() {
            out.why = Some(format!("the speed is a tag edit: {why}"));
            return Ok(out);
        }
        let path = format!("phantom_types[{}].direction_max_velocity", phantom.index);
        let (at, _, f) = tag_api::resolve(&self.tags, tag, &path)?;
        let write = TagAction::Write(TagWrite {
            tag,
            address: at + f.offset,
            bytes: plan.launch.speed.to_le_bytes().to_vec(),
            label: "direction_max_velocity".into(),
            merge: None,
        });
        self.perform(super::Action::Tag(write), false).map_err(|e| e.to_string())?;
        let _ = self.perform(super::Action::Tag(TagAction::Seal), false);
        out.speed = true;
        if phantom.direction_acceleration.is_none_or(|a| a <= 0.0) {
            out.warning = Some("the phantom's direction_acceleration is 0: nothing brings a rider up to the speed".into());
        }
        Ok(out)
    }
}
