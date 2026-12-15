//! The Lighting tool (docs/apps/studio/lighting-editor.md): every light of
//! the open level in one list, grouped by where it comes from, and the
//! edits of the one selected.
//!
//! | Kind | Read from | An edit goes to |
//! |---|---|---|
//! | Placed | the scenario's `light_fixtures` and their palette | a `set` patch of the level (`light_fixtures[i].<field>`), its light tag for the look |
//! | Light tags | the map's `ligh` tags | the tag (the open map's tag document, live in the game) |
//! | Emitters | the game's `sim.lights` glow rows (structure and object glow) | nothing: the glow is its shader's |
//! | Sun and sky | the scenario's skies, each sky's `lights` | the sky tag's light parameters |
//!
//! Placements are added, duplicated and deleted as `block` patches of the
//! level, moved as `set` patches, as `world.move` writes a placement's
//! move. The patches this tool wrote since the map's tags were read are
//! laid over the tag document's rows ([`overlay`]), so the list shows them
//! before the level loads again. Solo and mute switch the game's light
//! passes (`render.toggle light.skip<N>`), the light's number read off a
//! `render.pick` at the light once the World is framed on it.
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use content::package::{MapScope, Maps};
use map::{FourCC, TagId};
use serde_json::{Map as JsonMap, Value, json};
use ::tags::registry::Kind as FieldKind;
use ::tags::repo::TagKey;
use ::workspace::patches::{self, Patch};
use ::workspace::{BlockLine, Op};

use super::light_inspect::{LightInfo, PICK_REACH};
use super::{Action, App, TagAction, TagDoc, tag_api};

/// Where a light comes from: the list's groups, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LightKind {
    /// A scenario light placement (`light_fixtures`).
    Placed,
    /// A `ligh` tag, placed by the scenario, an object or an effect.
    Tag,
    /// A light the structure or an object's model gives off (glow).
    Emitter,
    /// The sun and the sky's other lights.
    Sun,
}

impl LightKind {
    pub const ALL: [LightKind; 4] = [LightKind::Placed, LightKind::Tag, LightKind::Emitter, LightKind::Sun];

    pub fn name(self) -> &'static str {
        match self {
            LightKind::Placed => "placed",
            LightKind::Tag => "tag",
            LightKind::Emitter => "emitter",
            LightKind::Sun => "sun",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LightKind::Placed => "Placed lights",
            LightKind::Tag => "Light tags",
            LightKind::Emitter => "Emitters",
            LightKind::Sun => "Sun and sky",
        }
    }

    pub fn parse(text: &str) -> Option<LightKind> {
        LightKind::ALL.into_iter().find(|k| k.name() == text)
    }
}

/// Whether a light is in the lightmaps, drawn live, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bake {
    /// Lightmaps only: it changes nothing until the level is baked again.
    Baked,
    /// Drawn live only.
    Dynamic,
    /// Drawn live and baked into the lightmaps.
    Both,
}

impl Bake {
    pub const ALL: [Bake; 3] = [Bake::Dynamic, Bake::Both, Bake::Baked];

    pub fn name(self) -> &'static str {
        match self {
            Bake::Baked => "baked",
            Bake::Dynamic => "dynamic",
            Bake::Both => "both",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Bake::Baked => "Baked",
            Bake::Dynamic => "Dynamic",
            Bake::Both => "Both",
        }
    }

    pub fn parse(text: &str) -> Option<Bake> {
        Bake::ALL.into_iter().find(|b| b.name() == text)
    }

    /// A `ligh` tag's `default_lightmap_setting`.
    fn of_tag(word: &str) -> Option<Bake> {
        Some(match word {
            "dynamic_only" => Bake::Dynamic,
            "dynamic_with_lightmaps" => Bake::Both,
            "lightmaps_only" => Bake::Baked,
            _ => return None,
        })
    }

    /// A placement's `lightmap_type`: `use_light_tag_setting` is its tag's.
    fn of_placement(word: &str, tag: Option<Bake>) -> Option<Bake> {
        match word {
            "dynamic_only" => Some(Bake::Dynamic),
            "dynamic_with_lightmaps" => Some(Bake::Both),
            "lightmaps_only" => Some(Bake::Baked),
            _ => tag,
        }
    }

    /// The placement's `lightmap_type` word that sets it.
    pub fn placement_word(self) -> &'static str {
        match self {
            Bake::Baked => "lightmaps_only",
            Bake::Dynamic => "dynamic_only",
            Bake::Both => "dynamic_with_lightmaps",
        }
    }
}

/// One light as the list shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// `placed:<i>`, `tag:<path>`, `emitter:<i>` or `sun:<sky path>/<i>`.
    pub id: String,
    pub kind: Option<LightKind>,
    /// What the row says first: the tag's last path part, the sky's.
    pub name: String,
    /// Where it comes from, in words: its tag, or its placement.
    pub source: String,
    /// The tag the look edits go to (`ligh:<path>`, `sky :<path>`).
    pub tag: Option<String>,
    pub tag_id: Option<TagId>,
    /// The scenario's `light_fixtures` row.
    pub placement: Option<usize>,
    pub colour: Option<[f32; 3]>,
    pub intensity: Option<f32>,
    /// A sphere's radius, else a cone's reach (`cutoff_distance`).
    pub radius: Option<f32>,
    pub falloff: Option<f32>,
    /// The cone's full angle in degrees; none for a sphere.
    pub cone: Option<f32>,
    /// `sphere`, `orthogonal`, `frustum`, `pyramid`.
    pub shape: Option<String>,
    /// The gel's bitmap (`bitm:<path>`).
    pub gel: Option<String>,
    /// It has a brightness or colour animation.
    pub flicker: Option<bool>,
    pub position: Option<[f32; 3]>,
    pub bake: Option<Bake>,
    /// The game's live lights of it (rows of the inspector's list).
    pub live: Vec<usize>,
    pub in_view: bool,
    /// The structure BSP it is in, for a rebake.
    pub bsp: Option<u16>,
    /// The placements of a tag, or the tag's placements for a placement.
    pub placed: usize,
    /// The placement takes its shape from itself (`custom_geometry`), not its tag.
    pub own_shape: bool,
    /// Why its look is not edited here, when it is not.
    pub read_only: Option<String>,
}

impl Row {
    pub fn kind(&self) -> LightKind {
        self.kind.unwrap_or(LightKind::Tag)
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind().name(),
            "name": self.name,
            "source": self.source,
            "tag": self.tag,
            "placement": self.placement,
            "colour": self.colour,
            "intensity": self.intensity,
            "radius": self.radius,
            "falloff": self.falloff,
            "cone": self.cone,
            "shape": self.shape,
            "gel": self.gel,
            "flicker": self.flicker,
            "position": self.position,
            "bake": self.bake.map(Bake::name),
            "live": self.live,
            "in_view": self.in_view,
            "bsp": self.bsp,
            "placed": self.placed,
            "own_shape": self.own_shape,
            "read_only": self.read_only,
        })
    }

    /// The sphere the World frames: the light, and a span its reach sets,
    /// as the inspector's Frame does.
    pub fn frame_sphere(&self) -> Option<([f32; 3], f32)> {
        let p = self.position?;
        let r = self.radius.map_or(1.0, |r| r * 0.5);
        Some((p, r.clamp(0.5, 6.0)))
    }
}

/// A solo or a mute waiting on the light's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Solo,
    Mute,
}

#[derive(Clone, Debug)]
pub struct Waiting {
    pub ask: Switch,
    pub id: String,
    pub position: [f32; 3],
    /// The pick goes out once the game's camera has come round.
    pub pick_at: Instant,
    pub asked: bool,
    pub until: Instant,
}

/// How long after Frame the number pick goes out, and how long it may take.
const PICK_DELAY: Duration = Duration::from_millis(400);
const PICK_WAIT: Duration = Duration::from_secs(4);
/// The light numbers a solo switches off: the game numbers lights in the
/// order they are first drawn (docs/extensions/agent/agent-api-edit.md,
/// "Light toggles"), so a level's lights sit well under this.
pub const SOLO_SPAN: u32 = 512;
/// How far out a light still counts as in view, world units.
const VIEW_REACH: f32 = 250.0;

/// What the tool holds between frames.
#[derive(Debug, Default)]
pub struct Editor {
    pub selected: Option<String>,
    /// The kinds the list leaves out.
    pub hidden: BTreeSet<LightKind>,
    /// Only the lights in the World's view.
    pub in_view: bool,
    /// The World shows the move gizmo on the selected placement.
    pub moving: bool,
    /// A gizmo drag of placement `.0`, where it is now.
    pub drag: Option<(usize, [f32; 3])>,
    /// The patch ids this tool wrote since the map's tags were read, and
    /// that read (`TagDoc::for_rev`).
    pub made: Vec<String>,
    pub made_for: Option<Option<u64>>,
    /// The solo light's number, and the numbers muted.
    pub solo: Option<u32>,
    pub muted: BTreeSet<u32>,
    /// `light.skip<N>` switches waiting for the next frame: `(N, on)`.
    pub toggles: Vec<(u32, bool)>,
    pub waiting: Option<Waiting>,
    /// A placement tag edit being dragged: one undo step to its end.
    pub dragging: Option<String>,
    /// The inspector's light the selection last followed.
    pub followed: Option<usize>,
    /// What the last action said.
    pub said: Option<String>,
}

impl Editor {
    /// The numbers switched off now.
    pub fn off(&self) -> BTreeSet<u32> {
        let mut off = self.muted.clone();
        if let Some(n) = self.solo {
            off.extend((0..SOLO_SPAN).filter(|&i| i != n));
        }
        off
    }

    /// Switches between what is off now and `then` (on the next frame).
    fn switch_to(&mut self, before: &BTreeSet<u32>) {
        let after = self.off();
        for n in before.difference(&after) {
            self.toggles.push((*n, true));
        }
        for n in after.difference(before) {
            self.toggles.push((*n, false));
        }
    }

    /// Every light back on.
    pub fn all_on(&mut self) {
        let before = self.off();
        self.solo = None;
        self.muted.clear();
        self.waiting = None;
        self.switch_to(&before);
    }

    pub fn json(&self) -> Value {
        json!({
            "selected": self.selected,
            "hidden": self.hidden.iter().map(|k| k.name()).collect::<Vec<_>>(),
            "in_view": self.in_view,
            "moving": self.moving,
            "solo": self.solo,
            "muted": self.muted,
            "waiting": self.waiting.as_ref().map(|w| json!({
                "ask": if w.ask == Switch::Solo { "solo" } else { "mute" },
                "id": w.id,
                "asked": w.asked,
            })),
            "said": self.said,
        })
    }
}

// ---- reading -------------------------------------------------------------

fn f32_of(v: &Value) -> Option<f32> {
    v.as_f64().map(|x| x as f32)
}

fn vec3_of(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([f32_of(a.first()?)?, f32_of(a.get(1)?)?, f32_of(a.get(2)?)?])
}

/// A field's JSON (`tag_api::value`), null when the path does not resolve.
fn field(doc: &TagDoc, tag: TagId, path: &str) -> Value {
    match tag_api::resolve(doc, tag, path) {
        Ok((at, _, f)) => tag_api::value(doc, tag, at, &f),
        Err(_) => Value::Null,
    }
}

/// The elements of the block at `path`.
fn count(doc: &TagDoc, tag: TagId, path: &str) -> usize {
    let Ok((at, _, f)) = tag_api::resolve(doc, tag, path) else { return 0 };
    let FieldKind::Block(child) = &f.kind else { return 0 };
    doc.block(tag, at + f.offset, child).map_or(0, |(n, _)| n as usize)
}

fn tag_id_of(doc: &TagDoc, key: &str) -> Option<TagId> {
    tag_api::find_tag(doc, key)
}

/// `ligh:objects\lights\lamp` as `lamp`.
pub fn short_name(key: &str) -> String {
    let path = key.split_once(':').map_or(key, |(_, p)| p);
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

/// A `ligh` tag's look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagLook {
    pub colour: Option<[f32; 3]>,
    pub intensity: Option<f32>,
    pub radius: Option<f32>,
    pub falloff: Option<f32>,
    pub cone: Option<f32>,
    pub shape: Option<String>,
    pub gel: Option<String>,
    pub flicker: Option<bool>,
    pub bake: Option<Bake>,
}

impl TagLook {
    pub fn read(doc: &TagDoc, tag: TagId) -> TagLook {
        let shape = field(doc, tag, "kind").as_str().map(str::to_owned);
        let sphere = shape.as_deref().is_none_or(|s| s == "sphere");
        let bounds = field(doc, tag, "intensity_bounds");
        let animated = count(doc, tag, "brightness_animation") + count(doc, tag, "colour_animation") > 0;
        TagLook {
            colour: vec3_of(&field(doc, tag, "diffuse_colour_upper")),
            intensity: bounds.as_array().and_then(|a| a.get(1)).and_then(f32_of).or_else(|| f32_of(&bounds)),
            radius: if sphere { f32_of(&field(doc, tag, "radius")) } else { f32_of(&field(doc, tag, "cutoff_distance")) },
            falloff: f32_of(&field(doc, tag, "falloff_distance")),
            cone: (!sphere).then(|| f32_of(&field(doc, tag, "field_of_view")).map(f32::to_degrees)).flatten(),
            shape,
            gel: field(doc, tag, "bitmap").as_str().map(str::to_owned),
            flicker: Some(animated),
            bake: field(doc, tag, "default_lightmap_setting").as_str().and_then(Bake::of_tag),
        }
    }
}

/// The scenario's light placements and their palette, as plain values:
/// each placement's fields by name (`position`, `palette_index`, ...).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fixtures {
    pub rows: Vec<JsonMap<String, Value>>,
    pub palette: Vec<Option<String>>,
}

/// The placement fields the tool reads.
const FIXTURE_FIELDS: [&str; 11] = [
    "palette_index",
    "position",
    "rotation",
    "flags",
    "light_type",
    "lightmap_type",
    "lightmap_light_scale",
    "field_of_view",
    "falloff_distance",
    "cutoff_distance",
    "origin_bsp_index",
];

impl Fixtures {
    pub fn read(doc: &TagDoc, scenario: TagId) -> Fixtures {
        let rows = (0..count(doc, scenario, "light_fixtures"))
            .map(|i| {
                FIXTURE_FIELDS
                    .iter()
                    .map(|f| ((*f).to_owned(), field(doc, scenario, &format!("light_fixtures[{i}].{f}"))))
                    .collect()
            })
            .collect();
        let palette = (0..count(doc, scenario, "light_fixture_palette"))
            .map(|i| field(doc, scenario, &format!("light_fixture_palette[{i}].light")).as_str().map(str::to_owned))
            .collect();
        Fixtures { rows, palette }
    }

    /// The palette entry naming `tag`.
    pub fn palette_of(&self, tag: &str) -> Option<usize> {
        self.palette.iter().position(|p| p.as_deref() == Some(tag))
    }

    /// The tag placement `i` places.
    pub fn tag_of(&self, i: usize) -> Option<&str> {
        let p = self.rows.get(i)?.get("palette_index")?.as_i64()?;
        self.palette.get(usize::try_from(p).ok()?)?.as_deref()
    }
}

/// Splits `light_fixtures[3].position` into the block, the element and the field.
fn split_path(path: &str) -> Option<(&str, usize, &str)> {
    let (block, rest) = path.split_once('[')?;
    let (i, tail) = rest.split_once(']')?;
    Some((block, i.parse().ok()?, tail.strip_prefix('.')?))
}

fn applies(maps: &Maps, map: &str) -> bool {
    match maps {
        Maps::Names(names) => names.iter().any(|n| n.eq_ignore_ascii_case(map)),
        Maps::Scope(MapScope::All) => true,
        Maps::Scope(_) => false,
    }
}

/// `base` with the patches of `scenario` (its `scnr:<path>`) among
/// `made` laid over it, in the list's order: a block line adds (a copy
/// of `like`, else a blank row), removes or moves a row of
/// `light_fixtures` or `light_fixture_palette`, a set line replaces one
/// field. What the level shows once it loads with them.
pub fn overlay(mut base: Fixtures, list: &[Patch], made: &[String], scenario: &str, map: &str) -> Fixtures {
    for p in list.iter().filter(|p| p.on && p.tag == scenario && made.contains(&p.id) && applies(&p.maps, map)) {
        for b in &p.block {
            match b.path.as_str() {
                "light_fixtures" => block_line(&mut base.rows, b, JsonMap::new()),
                "light_fixture_palette" => block_line(&mut base.palette, b, None),
                _ => {}
            }
        }
        for s in &p.set {
            let Some((block, i, name)) = split_path(&s.path) else { continue };
            let value = serde_json::to_value(&s.value).unwrap_or(Value::Null);
            match block {
                "light_fixtures" => {
                    if let Some(row) = base.rows.get_mut(i) {
                        row.insert(name.to_owned(), value);
                    }
                }
                "light_fixture_palette" if name == "light" => {
                    if let Some(slot) = base.palette.get_mut(i) {
                        *slot = value.as_str().map(str::to_owned);
                    }
                }
                _ => {}
            }
        }
    }
    base
}

fn block_line<T: Clone>(rows: &mut Vec<T>, b: &BlockLine, blank: T) {
    match b.op {
        Op::Add => {
            let row = b.like.and_then(|i| rows.get(i).cloned()).unwrap_or(blank);
            rows.push(row);
        }
        Op::Remove => {
            if let Some(i) = b.index.filter(|&i| i < rows.len()) {
                rows.remove(i);
            }
        }
        Op::Move => {
            if let (Some(i), Some(to)) = (b.index, b.to)
                && i < rows.len()
                && to < rows.len()
            {
                let row = rows.remove(i);
                rows.insert(to, row);
            }
        }
    }
}

/// Whether `p` is in front of `camera` within its picture, near enough.
pub fn in_view(camera: &scenario_edit::geometry::Camera, p: [f32; 3]) -> bool {
    let eye = camera.eye();
    let f = camera.forward();
    let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-3 {
        return true;
    }
    let along = (d[0] * f[0] + d[1] * f[1] + d[2] * f[2]) / len;
    // The picture's wider half-angle: a 16:9 view's horizontal one.
    let half = (camera.fov_y * 0.5 * 16.0 / 9.0).min(1.5);
    len <= VIEW_REACH && along >= half.cos()
}

/// The open scenario: its tag and its key (`scnr:<path>`).
fn scenario(app: &App) -> Option<(TagId, String)> {
    let id = app.session.scenario()?.tag;
    let t = app.tags.tag(id)?;
    Some((id, ::workspace::edits::key_text(&TagKey::new(t.group, &t.name))))
}

fn key_of(doc: &TagDoc, id: TagId) -> Option<String> {
    let t = doc.tag(id)?;
    Some(::workspace::edits::key_text(&TagKey::new(t.group, &t.name)))
}

/// The patch list of the write target, for the overlay.
fn made_patches(app: &mut App) -> Vec<Patch> {
    let rev = Some(app.tags.for_rev);
    if app.lighting_tool.made_for != rev {
        // The tags were read again: the patches are in them now.
        app.lighting_tool.made.clear();
        app.lighting_tool.made_for = rev;
    }
    if app.lighting_tool.made.is_empty() {
        return Vec::new();
    }
    let pkg = app.patch_package(None);
    app.patches_read(&pkg).unwrap_or_default()
}

/// The placements as the level will load them.
pub fn fixtures(app: &mut App) -> Option<Fixtures> {
    app.sync_tags();
    let (id, key) = scenario(app)?;
    let base = Fixtures::read(&app.tags, id);
    let list = made_patches(app);
    let map = super::places::here_map(app).unwrap_or_default();
    Some(overlay(base, &list, &app.lighting_tool.made, &key, &map))
}

/// Every light of the open level, in the list's order: placed lights,
/// light tags, emitters, then the sun and sky.
pub fn rows(app: &mut App) -> Vec<Row> {
    let mut out = Vec::new();
    let live: Vec<LightInfo> = app.pairing.light_tools.inspect.lights.clone().unwrap_or_default();
    let fixtures = fixtures(app).unwrap_or_default();
    let doc = &app.tags;
    let camera = *app.session.camera();
    let drag = app.lighting_tool.drag;
    let looks = |key: &str| tag_id_of(doc, key).map(|id| (id, TagLook::read(doc, id)));

    // Placed lights.
    for (i, f) in fixtures.rows.iter().enumerate() {
        let key = fixtures.tag_of(i).map(str::to_owned);
        let (tag_id, look) = key.as_deref().and_then(looks).map_or((None, TagLook::default()), |(id, l)| (Some(id), l));
        let own_shape = f.get("flags").and_then(Value::as_array).is_some_and(|a| a.iter().any(|b| b == "custom_geometry"));
        let position = match drag {
            Some((d, at)) if d == i => Some(at),
            _ => f.get("position").and_then(vec3_of),
        };
        let lt = f.get("lightmap_type").and_then(Value::as_str).unwrap_or("use_light_tag_setting");
        let bsp = f.get("origin_bsp_index").and_then(Value::as_i64).and_then(|b| u16::try_from(b).ok());
        let pick = |name: &str| f.get(name).and_then(f32_of).filter(|v| *v > 0.0);
        let shape = if own_shape { f.get("light_type").and_then(Value::as_str).map(str::to_owned) } else { look.shape.clone() };
        let sphere = shape.as_deref().is_none_or(|s| s == "sphere");
        let placed = (0..fixtures.rows.len()).filter(|&j| fixtures.tag_of(j) == key.as_deref()).count();
        out.push(Row {
            id: format!("placed:{i}"),
            kind: Some(LightKind::Placed),
            name: key.as_deref().map_or_else(|| format!("Light {i}"), short_name),
            source: format!("light_fixtures[{i}]{}", key.as_deref().map_or(String::new(), |k| format!(" · {k}"))),
            tag: key.clone(),
            tag_id,
            placement: Some(i),
            colour: look.colour,
            intensity: look.intensity,
            radius: if own_shape && !sphere { pick("cutoff_distance") } else { look.radius },
            falloff: if own_shape { pick("falloff_distance") } else { look.falloff },
            cone: if own_shape && !sphere { pick("field_of_view") } else { look.cone },
            shape,
            gel: look.gel.clone(),
            flicker: look.flicker,
            position,
            bake: Bake::of_placement(lt, look.bake),
            live: live.iter().filter(|l| l.placement == Some(i as i64)).map(|l| l.index).collect(),
            in_view: position.is_some_and(|p| in_view(&camera, p)),
            bsp,
            placed,
            own_shape,
            read_only: key.is_none().then(|| "Its palette entry names no light tag".to_owned()),
        });
    }

    // Light tags.
    let placed_keys: Vec<Option<&str>> = (0..fixtures.rows.len()).map(|i| fixtures.tag_of(i)).collect();
    for t in doc.tags().iter().filter(|t| t.group == FourCC(*b"ligh")) {
        let Some(key) = key_of(doc, t.id) else { continue };
        let look = TagLook::read(doc, t.id);
        let handle = format!("{:#010x}", t.id.0);
        let live_rows: Vec<&LightInfo> = live.iter().filter(|l| l.definition.as_deref() == Some(handle.as_str())).collect();
        let position = live_rows.first().map(|l| l.position);
        out.push(Row {
            id: format!("tag:{}", t.name),
            kind: Some(LightKind::Tag),
            name: short_name(&key),
            source: key.clone(),
            tag: Some(key.clone()),
            tag_id: Some(t.id),
            colour: look.colour,
            intensity: look.intensity,
            radius: look.radius,
            falloff: look.falloff,
            cone: look.cone,
            shape: look.shape,
            gel: look.gel,
            flicker: look.flicker,
            position,
            // An object's or an effect's light is drawn live; a placed
            // one is as its tag says.
            bake: look.bake.or(Some(Bake::Dynamic)),
            live: live_rows.iter().map(|l| l.index).collect(),
            in_view: live_rows.iter().any(|l| in_view(&camera, l.position)),
            placed: placed_keys.iter().filter(|k| **k == Some(key.as_str())).count(),
            ..Row::default()
        });
    }

    // Emitters: the game's glow lights.
    for l in live.iter().filter(|l| matches!(l.source.as_str(), "structure" | "glow")) {
        let structure = l.source == "structure";
        let named = |h: &Option<String>| {
            h.as_deref()
                .and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok())
                .and_then(|id| key_of(doc, TagId(id)))
        };
        let shader = named(&l.shader);
        let from = if structure { shader.clone().unwrap_or_else(|| "the structure".into()) } else { l.handle.clone().unwrap_or_default() };
        out.push(Row {
            id: format!("emitter:{}", l.index),
            kind: Some(LightKind::Emitter),
            name: if structure {
                shader.as_deref().map_or_else(|| "Structure glow".to_owned(), short_name)
            } else {
                named(&l.definition).as_deref().map_or_else(|| "Object glow".to_owned(), short_name)
            },
            source: format!("{} glow · {from}{}", if structure { "Structure" } else { "Object" }, l.region.map_or(String::new(), |r| format!(" region {r}"))),
            tag: shader,
            colour: l.colour.map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]),
            intensity: l.intensity.map(|i| i as f32),
            radius: l.radius.map(|r| r as f32),
            position: Some(l.position),
            bake: Some(Bake::Dynamic),
            live: vec![l.index],
            in_view: in_view(&camera, l.position),
            read_only: Some(if structure {
                "A structure glow is its shader's: edit the shader's glow".to_owned()
            } else {
                "An object's glow is its model's shader's".to_owned()
            }),
            ..Row::default()
        });
    }

    // The sun and the sky's lights.
    if let Some((scnr, _)) = scenario(app) {
        for s in 0..count(doc, scnr, "skies") {
            let Some(sky_key) = field(doc, scnr, &format!("skies[{s}].sky")).as_str().map(str::to_owned) else { continue };
            let Some(sky) = tag_id_of(doc, &sky_key) else { continue };
            for i in 0..count(doc, sky, "lights") {
                let p = |name: &str| field(doc, sky, &format!("lights[{i}].parameters[0].{name}"));
                out.push(Row {
                    id: format!("sun:{}/{i}", short_name(&sky_key)),
                    kind: Some(LightKind::Sun),
                    name: if i == 0 { "Sun".to_owned() } else { format!("Sky light {i}") },
                    source: format!("{sky_key} · lights[{i}]"),
                    tag: Some(sky_key.clone()),
                    tag_id: Some(sky),
                    placement: Some(i),
                    colour: vec3_of(&p("color")),
                    intensity: f32_of(&p("power")),
                    bake: Some(Bake::Both),
                    in_view: true,
                    ..Row::default()
                });
            }
        }
    }
    out
}

/// The rows the list shows: its kind filters and In view.
pub fn shown(app: &App, rows: Vec<Row>) -> Vec<Row> {
    let e = &app.lighting_tool;
    rows.into_iter()
        .filter(|r| !e.hidden.contains(&r.kind()))
        .filter(|r| !e.in_view || r.in_view)
        .collect()
}

pub fn find(app: &mut App, id: &str) -> Option<Row> {
    rows(app).into_iter().find(|r| r.id == id)
}

// ---- writing -------------------------------------------------------------

/// An edit of a light's look or placement: what is given changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    pub colour: Option<[f32; 3]>,
    pub intensity: Option<f32>,
    pub radius: Option<f32>,
    pub falloff: Option<f32>,
    pub cone: Option<f32>,
    /// `Some(None)` takes the gel off.
    pub gel: Option<Option<String>>,
    /// `Some(false)` takes the flicker off; it is not made here.
    pub flicker: Option<bool>,
    pub bake: Option<Bake>,
    pub position: Option<[f32; 3]>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        *self == Edit::default()
    }
}

/// What an edit wrote: each line `{to, path, value}` (`to` is `tag` or `patch`).
pub type Wrote = Vec<Value>;

fn merge_key(tag: TagId, path: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ("lighting", tag.0, path).hash(&mut h);
    h.finish()
}

/// One tag field set through the open map's tag document, as `tag.set`
/// does: live in the game through the fan-out. While `drag`, the writes
/// of one field merge into one undo step.
fn tag_set(app: &mut App, tag: TagId, path: &str, v: Value, drag: bool) -> Result<(), String> {
    let action = tag_api::set_field(&app.tags, tag, path, &v).map_err(|e| format!("{path}: {e}"))?;
    let action = match action {
        TagAction::Write(mut w) if drag => {
            w.merge = Some(merge_key(tag, path));
            TagAction::Write(w)
        }
        a => a,
    };
    let mark = app.tags.undo_len();
    if let Err(r) = app.perform(Action::Tag(action), false) {
        app.roll_back_tags(mark);
        return Err(match r {
            super::Refused::Failed(e) => e,
            super::Refused::Unsaved(_) => "another tool has unsaved edits: save or revert them first".to_owned(),
        });
    }
    if !drag {
        let _ = app.perform(Action::Tag(TagAction::Seal), false);
    }
    Ok(())
}

/// Ends a drag's undo step.
pub fn seal(app: &mut App) {
    if app.lighting_tool.dragging.take().is_some() {
        let _ = app.perform(Action::Tag(TagAction::Seal), false);
    }
}

fn scale_pair(old: &Value, top: f32) -> Value {
    let a: Vec<f32> = old.as_array().map(|a| a.iter().filter_map(f32_of).collect()).unwrap_or_default();
    match a[..] {
        [lo, hi] if hi.abs() > 1e-6 => json!([lo * top / hi, top]),
        _ => json!([top, top]),
    }
}

/// The lower colour keeps its share of the upper one.
fn scale_colour(lower: Option<[f32; 3]>, upper: Option<[f32; 3]>, to: [f32; 3]) -> [f32; 3] {
    match (lower, upper) {
        (Some(l), Some(u)) => [0, 1, 2].map(|i| if u[i] > 1e-6 { (l[i] / u[i] * to[i]).clamp(0.0, 1.0) } else { to[i] }),
        _ => to,
    }
}

/// The look of `ligh` tag `tag`: colour, intensity, radius, falloff, cone,
/// gel and flicker, each a field of the tag.
fn tag_look(app: &mut App, tag: TagId, e: &Edit, drag: bool, wrote: &mut Wrote) -> Result<(), String> {
    let doc = &app.tags;
    let sphere = field(doc, tag, "kind").as_str().is_none_or(|s| s == "sphere");
    let mut sets: Vec<(String, Value)> = Vec::new();
    if let Some(c) = e.colour {
        let lower = vec3_of(&field(doc, tag, "diffuse_colour_lower"));
        let upper = vec3_of(&field(doc, tag, "diffuse_colour_upper"));
        sets.push(("diffuse_colour_lower".into(), json!(scale_colour(lower, upper, c))));
        sets.push(("diffuse_colour_upper".into(), json!(c)));
    }
    if let Some(i) = e.intensity {
        sets.push(("intensity_bounds".into(), scale_pair(&field(doc, tag, "intensity_bounds"), i.max(0.0))));
    }
    if let Some(r) = e.radius {
        sets.push((if sphere { "radius" } else { "cutoff_distance" }.into(), json!(r.max(0.0))));
    }
    if let Some(f) = e.falloff {
        sets.push(("falloff_distance".into(), json!(f.max(0.0))));
    }
    if let Some(c) = e.cone {
        if sphere {
            return Err("a sphere light has no cone".into());
        }
        sets.push(("field_of_view".into(), json!(c.clamp(1.0, 179.0).to_radians())));
    }
    if let Some(g) = &e.gel {
        sets.push(("bitmap".into(), g.as_ref().map_or(Value::Null, |g| json!(g))));
    }
    if let Some(b) = e.bake {
        sets.push(("default_lightmap_setting".into(), json!(b.placement_word())));
    }
    for (path, v) in sets {
        tag_set(app, tag, &path, v.clone(), drag)?;
        wrote.push(json!({"to": "tag", "path": path, "value": v}));
    }
    if e.flicker == Some(true) {
        return Err("a flicker is made in the tag's brightness animation (the tag editor's function editor)".into());
    }
    if e.flicker == Some(false) {
        for path in ["brightness_animation", "colour_animation"] {
            if count(&app.tags, tag, path) == 0 {
                continue;
            }
            let action = tag_api::block(&app.tags, tag, path, super::tag_doc::BlockOp::Clear)?;
            app.perform(Action::Tag(action), false).map_err(|_| format!("{path}: not cleared"))?;
            let _ = app.perform(Action::Tag(TagAction::Seal), false);
            wrote.push(json!({"to": "tag", "path": path, "value": []}));
        }
    }
    if drag {
        app.lighting_tool.dragging = Some(format!("{:#x}", tag.0));
    }
    Ok(())
}

/// The level's write target, the maps a level patch takes, and its scenario key.
fn level(app: &mut App) -> Result<(String, Maps, String), String> {
    let (_, key) = scenario(app).ok_or("no level is open")?;
    let map = super::places::here_map(app).ok_or("no level is open")?;
    Ok((app.patch_package(None), Maps::Names(vec![map]), key))
}

/// A `set` patch of the level's scenario, one line, replacing the one of
/// the same path this tool wrote (as `patches.add` does).
pub fn placement_set(app: &mut App, index: usize, name: &str, value: Value, label: &str) -> Result<String, String> {
    let (pkg, maps, key) = level(app)?;
    let path = format!("light_fixtures[{index}].{name}");
    let line = ::workspace::edits::checked_line(&key, &path, &value)?;
    let made = app.lighting_tool.made.clone();
    let mut id = String::new();
    app.patches_edit(&pkg, |list| {
        // Only the newest patch is replaced: a block line after an older
        // one moves the rows it names.
        let same = list.last_mut().filter(|p| {
            p.tag == key && p.maps == maps && p.block.is_empty() && p.set.len() == 1 && p.set[0].path == path && made.contains(&p.id)
        });
        match same {
            Some(p) => {
                p.set[0].value = line.value.clone();
                id = p.id.clone();
            }
            None => {
                id = patches::next_id(list);
                let mut p = Patch::set(&id, &key, maps.clone(), line.clone());
                p.label = Some(label.to_owned());
                list.push(p);
            }
        }
        Ok(())
    })?;
    if !app.lighting_tool.made.contains(&id) {
        app.lighting_tool.made.push(id.clone());
    }
    Ok(id)
}

/// A `block` patch of the level's scenario: one line on `path`.
fn block_patch(app: &mut App, path: &str, line: BlockLine, label: &str) -> Result<String, String> {
    let (pkg, maps, key) = level(app)?;
    let mut id = String::new();
    app.patches_edit(&pkg, |list| {
        id = patches::next_id(list);
        list.push(Patch {
            id: id.clone(),
            label: Some(label.to_owned()),
            tag: key.clone(),
            maps: maps.clone(),
            on: true,
            block: vec![BlockLine { path: path.to_owned(), ..line }],
            set: Vec::new(),
            raw: None,
            new: None,
            take: None,
        });
        Ok(())
    })?;
    app.lighting_tool.made.push(id.clone());
    Ok(id)
}

/// Edits light `id`: a tag light's look on its tag; a placement's move,
/// bake and own shape as level patches and its look on its tag; the sun's
/// colour and strength on the sky tag. Refused, saying why, for an emitter
/// and for what a kind does not have.
pub fn edit(app: &mut App, id: &str, e: &Edit, drag: bool) -> Result<Wrote, String> {
    if e.is_empty() {
        return Err("nothing to change: give colour, intensity, radius, falloff, cone, gel, flicker, bake or position".into());
    }
    let row = find(app, id).ok_or_else(|| format!("no light {id} (light.list lists them)"))?;
    let mut wrote = Wrote::new();
    match row.kind() {
        LightKind::Emitter => return Err(row.read_only.unwrap_or_else(|| "an emitter is read here".into())),
        LightKind::Sun => {
            let sky = row.tag_id.ok_or("the sky tag is not in this map")?;
            let i = row.placement.unwrap_or(0);
            if e.radius.is_some() || e.falloff.is_some() || e.cone.is_some() || e.gel.is_some() || e.flicker.is_some() || e.position.is_some() || e.bake.is_some() {
                return Err("the sun takes colour and intensity here; its direction and time are the Environment tool's (world.sun, env.set)".into());
            }
            if let Some(c) = e.colour {
                let path = format!("lights[{i}].parameters[0].color");
                tag_set(app, sky, &path, json!(c), drag)?;
                wrote.push(json!({"to": "tag", "path": path, "value": c}));
            }
            if let Some(p) = e.intensity {
                let path = format!("lights[{i}].parameters[0].power");
                tag_set(app, sky, &path, json!(p.max(0.0)), drag)?;
                wrote.push(json!({"to": "tag", "path": path, "value": p}));
            }
            if drag {
                app.lighting_tool.dragging = Some(format!("{:#x}", sky.0));
            }
        }
        LightKind::Tag => {
            if e.position.is_some() {
                return Err("a light tag has no place of its own: move one of its placements".into());
            }
            let tag = row.tag_id.ok_or("the tag is not in this map")?;
            tag_look(app, tag, e, drag, &mut wrote)?;
        }
        LightKind::Placed => {
            let i = row.placement.ok_or("no placement")?;
            if let Some(p) = e.position {
                if drag {
                    app.lighting_tool.drag = Some((i, p));
                } else {
                    app.lighting_tool.drag = None;
                    let pid = placement_set(app, i, "position", json!(p), &format!("Move light {i}"))?;
                    wrote.push(json!({"to": "patch", "id": pid, "path": format!("light_fixtures[{i}].position"), "value": p}));
                }
            }
            if let Some(b) = e.bake {
                let pid = placement_set(app, i, "lightmap_type", json!(b.placement_word()), &format!("Light {i} {}", b.label()))?;
                wrote.push(json!({"to": "patch", "id": pid, "path": format!("light_fixtures[{i}].lightmap_type"), "value": b.placement_word()}));
            }
            // Its own shape when it has one; else the tag's.
            let mut look = Edit { colour: e.colour, intensity: e.intensity, gel: e.gel.clone(), flicker: e.flicker, ..Edit::default() };
            if row.own_shape {
                for (name, v) in [("cutoff_distance", e.radius), ("falloff_distance", e.falloff), ("field_of_view", e.cone)] {
                    if let Some(v) = v {
                        let pid = placement_set(app, i, name, json!(v.max(0.0)), &format!("Light {i} {name}"))?;
                        wrote.push(json!({"to": "patch", "id": pid, "path": format!("light_fixtures[{i}].{name}"), "value": v}));
                    }
                }
            } else {
                look.radius = e.radius;
                look.falloff = e.falloff;
                look.cone = e.cone;
            }
            if !look.is_empty() {
                let tag = row.tag_id.ok_or_else(|| row.read_only.clone().unwrap_or_else(|| "its tag is not in this map".into()))?;
                tag_look(app, tag, &look, drag, &mut wrote)?;
            }
        }
    }
    Ok(wrote)
}

/// Adds a placement of `tag` (`ligh:<path>`) at `at`: a copy of one of
/// its placements when there is one, else a new row, its palette entry
/// added when the palette lacks the tag. Answers the new row's id.
pub fn add(app: &mut App, tag: &str, at: [f32; 3]) -> Result<String, String> {
    if tag_id_of(&app.tags, tag).is_none_or(|id| app.tags.tag(id).is_none_or(|t| t.group != FourCC(*b"ligh"))) {
        return Err(format!("{tag} is not a light tag of this map (light.list lists them)"));
    }
    let f = fixtures(app).ok_or("no level is open")?;
    let n = f.rows.len();
    if let Some(like) = (0..n).find(|&i| f.tag_of(i) == Some(tag)) {
        block_patch(app, "light_fixtures", BlockLine { path: String::new(), op: Op::Add, like: Some(like), index: None, to: None }, &format!("Add light {n}"))?;
    } else {
        let palette = match f.palette_of(tag) {
            Some(p) => p,
            None => {
                let p = f.palette.len();
                block_patch(app, "light_fixture_palette", BlockLine { path: String::new(), op: Op::Add, like: None, index: None, to: None }, "Add light palette entry")?;
                let (pkg, maps, key) = level(app)?;
                let path = format!("light_fixture_palette[{p}].light");
                let line = ::workspace::edits::checked_line(&key, &path, &json!(tag))?;
                let mut pid = String::new();
                app.patches_edit(&pkg, |list| {
                    pid = patches::next_id(list);
                    let mut x = Patch::set(&pid, &key, maps, line);
                    x.label = Some("Light palette entry".into());
                    list.push(x);
                    Ok(())
                })?;
                app.lighting_tool.made.push(pid);
                p
            }
        };
        block_patch(app, "light_fixtures", BlockLine { path: String::new(), op: Op::Add, like: None, index: None, to: None }, &format!("Add light {n}"))?;
        for (name, v) in [
            ("palette_index", json!(palette)),
            ("name_index", json!(-1)),
            ("scale", json!(1.0)),
            ("editor_folder_index", json!(-1)),
            ("power_group_index", json!(-1)),
            ("position_group_index", json!(-1)),
        ] {
            placement_set(app, n, name, v, &format!("Add light {n}"))?;
        }
    }
    placement_set(app, n, "position", json!(at), &format!("Add light {n}"))?;
    Ok(format!("placed:{n}"))
}

/// A copy of placement `i`, a little beside it. Answers the new row's id.
pub fn duplicate(app: &mut App, i: usize) -> Result<String, String> {
    let f = fixtures(app).ok_or("no level is open")?;
    let row = f.rows.get(i).ok_or_else(|| format!("no placement {i}"))?;
    let at = row.get("position").and_then(vec3_of);
    let n = f.rows.len();
    block_patch(app, "light_fixtures", BlockLine { path: String::new(), op: Op::Add, like: Some(i), index: None, to: None }, &format!("Duplicate light {i}"))?;
    if let Some(p) = at {
        placement_set(app, n, "position", json!([p[0] + 0.5, p[1], p[2]]), &format!("Duplicate light {i}"))?;
    }
    Ok(format!("placed:{n}"))
}

/// Deletes placement `i`: the rows after it move up one.
pub fn delete(app: &mut App, i: usize) -> Result<(), String> {
    let f = fixtures(app).ok_or("no level is open")?;
    if i >= f.rows.len() {
        return Err(format!("no placement {i}: the level has {}", f.rows.len()));
    }
    block_patch(app, "light_fixtures", BlockLine { path: String::new(), op: Op::Remove, like: None, index: Some(i), to: None }, &format!("Delete light {i}"))?;
    if app.lighting_tool.selected.as_deref() == Some(format!("placed:{i}").as_str()) {
        app.lighting_tool.selected = None;
    }
    Ok(())
}

/// Brings the World's camera round to the light.
pub fn frame(app: &mut App, row: &Row) -> Result<(), String> {
    let (centre, radius) = row.frame_sphere().ok_or("it has no place in the level to frame")?;
    let to = crate::camera::frame_sphere(app.session.camera(), centre, radius);
    let camera = app.session.camera_mut();
    *camera = to;
    camera.exact = None;
    Ok(())
}

/// Solos or mutes `row`: frames it, then a pick at the centre once the
/// game has come round reads its number, and the switches go out.
pub fn switch(app: &mut App, row: &Row, ask: Switch, now: Instant) -> Result<(), String> {
    if app.pairing.published.is_none() {
        return Err("no game is paired: solo and mute switch the game's lights".into());
    }
    let position = row.position.ok_or("it has no place to find it by")?;
    frame(app, row)?;
    app.lighting_tool.waiting = Some(Waiting { ask, id: row.id.clone(), position, pick_at: now + PICK_DELAY, asked: false, until: now + PICK_WAIT });
    app.lighting_tool.said = Some(format!("Finding {}'s number in the game", row.name));
    Ok(())
}

/// The number of the light at `position` among a pick's lights (`n`).
pub fn number_of(picked: &[Value], position: [f32; 3]) -> Option<u32> {
    picked
        .iter()
        .filter_map(|l| {
            let p = vec3_of(&l["position"])?;
            let n = u32::try_from(l["n"].as_u64()?).ok()?;
            let d = (0..3).map(|i| (p[i] - position[i]).powi(2)).sum::<f32>().sqrt();
            (d <= PICK_REACH * 4.0).then_some((d, n))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| n)
}

/// Once a frame (`Play::light_tools_pump`): a waiting solo or mute asks its
/// pick, and reads the answer into switches.
pub fn tick(app: &mut App, now: Instant) {
    let Some(w) = app.lighting_tool.waiting.clone() else { return };
    if now >= w.until {
        app.lighting_tool.waiting = None;
        app.lighting_tool.said = Some("The game named no light there: frame it closer and try again".into());
        return;
    }
    let inspect = &mut app.pairing.light_tools.inspect;
    if !w.asked {
        if now >= w.pick_at {
            inspect.picked = None;
            inspect.pick([0.5, 0.5], false);
            if let Some(x) = app.lighting_tool.waiting.as_mut() {
                x.asked = true;
            }
        }
        return;
    }
    if !inspect.pending.is_empty() {
        return;
    }
    let Some((_, picked)) = inspect.picked.as_ref() else { return };
    let found = number_of(picked, w.position);
    app.lighting_tool.waiting = None;
    let Some(n) = found else {
        app.lighting_tool.said = Some("The pick at the light found no light of the game there".into());
        return;
    };
    let before = app.lighting_tool.off();
    match w.ask {
        Switch::Solo => {
            app.lighting_tool.solo = Some(n);
            app.lighting_tool.muted.remove(&n);
            app.lighting_tool.said = Some(format!("Solo: light {n} alone"));
        }
        Switch::Mute => {
            app.lighting_tool.muted.insert(n);
            app.lighting_tool.said = Some(format!("Muted light {n}"));
        }
    }
    app.lighting_tool.switch_to(&before);
}

/// The light's BSP baked again through the bake queue.
pub fn rebake(app: &mut App, row: &Row) -> Result<String, String> {
    let map = super::places::here_map(app).ok_or("no level is open")?;
    let bsp = row.bsp.unwrap_or(0);
    let plan = super::light_queue::Plan {
        maps: vec![map.clone()],
        bsps: super::light_bake::Bsps::One(bsp),
        tier: "draft".into(),
        memory: "balanced".into(),
        skip_up_to_date: false,
    };
    app.light_queue_start(plan)?;
    Ok(format!("Baking {map} BSP {bsp} (draft)"))
}

#[cfg(test)]
#[path = "lighting_tests.rs"]
mod tests;
