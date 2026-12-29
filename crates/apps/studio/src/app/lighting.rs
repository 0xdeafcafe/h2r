//! The Lighting tool (docs/apps/studio/lighting-editor.md): every light of
//! the open level in one list, grouped by where it comes from, and the
//! edits of the one selected.
//!
//! | Kind | Read from | An edit goes to |
//! |---|---|---|
//! | Placed | the open level's `light_fixtures` rows ([`placed`]) | the row, as any placement's edit does; its light tag for the look |
//! | Light tags | the map's `ligh` tags | the tag (the open map's tag document, live in the game) |
//! | Emitters | the game's `sim.lights` glow rows (structure and object glow) | nothing: the glow is its shader's |
//! | Sun and sky | the scenario's skies, each sky's `lights` | the sky tag's light parameters |
//!
//! A placement is added, duplicated, moved and deleted in the open level
//! (`Session::apply`): one undo step each, saved with the level
//! (`app::level_file`). The tool keeps no rows of its own. Solo and mute
//! switch the game's light passes (`render.toggle light.skip<N>`), the
//! light's number read off a `render.pick` at the light once the World is
//! framed on it.
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use map::{FourCC, TagId};
use scenario_edit::edit::{Command, Op, SetField};
use scenario_edit::{BlockKind, PaletteSlot, Value as Field};
use serde_json::{Value, json};
use ::tags::registry::Kind as FieldKind;
use ::tags::repo::TagKey;

use super::light_inspect::{LightInfo, PICK_REACH};
use super::new_light::Coming;
#[cfg(feature = "native")]
use super::new_light::InPlay;
use super::{Action, App, TagAction, TagDoc, tag_api};

/// The level's list of light placements.
const LIGHTS: BlockKind = BlockKind::LightFixtures;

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

    /// A placement's lightmap type: 0 is its tag's.
    fn of_placement(value: i64, tag: Option<Bake>) -> Option<Bake> {
        match value {
            1 => Some(Bake::Dynamic),
            2 => Some(Bake::Both),
            3 => Some(Bake::Baked),
            _ => tag,
        }
    }

    /// The placement's lightmap type that sets it.
    pub(super) fn placement_value(self) -> i64 {
        match self {
            Bake::Dynamic => 1,
            Bake::Both => 2,
            Bake::Baked => 3,
        }
    }

    /// The word for it in a light tag and a placement.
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
    /// Its lens flare (`lens:<path>`).
    pub flare: Option<String>,
    /// It has a brightness or colour animation.
    pub flicker: Option<bool>,
    pub position: Option<[f32; 3]>,
    /// The way a placed cone points, one long.
    pub aim: Option<[f32; 3]>,
    /// The point the placement is aimed at, when it names one.
    pub target: Option<[f32; 3]>,
    pub bake: Option<Bake>,
    /// The game's live lights of it (rows of the inspector's list).
    pub live: Vec<usize>,
    pub in_view: bool,
    /// The structure BSP it is in, for a rebake.
    pub bsp: Option<u16>,
    /// The placements of a tag, or the tag's placements for a placement.
    pub placed: usize,
    /// The placement has a shape of its own (light flags, bit 0), not its tag's.
    pub own_shape: bool,
    /// Its light tag is a package's, and the open map does not hold it
    /// ([`super::new_light`]).
    pub to_come: bool,
    /// Why its look is not edited here, when it is not.
    pub read_only: Option<String>,
}

impl Row {
    pub fn kind(&self) -> LightKind {
        self.kind.unwrap_or(LightKind::Tag)
    }

    /// The placement has a cone of its own.
    fn own_cone(&self) -> bool {
        self.own_shape && self.shape.as_deref().is_some_and(|s| s != "sphere")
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
            "flare": self.flare,
            "flicker": self.flicker,
            "position": self.position,
            "aim": self.aim,
            "bake": self.bake.map(Bake::name),
            "live": self.live,
            "in_view": self.in_view,
            "bsp": self.bsp,
            "placed": self.placed,
            "own_shape": self.own_shape,
            "to_come": self.to_come,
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
    /// The places of [`PICK_AT`] that found nothing.
    pub tried: usize,
    pub until: Instant,
}

/// How long after Frame the number pick goes out, and how long it may take.
const PICK_DELAY: Duration = Duration::from_millis(400);
const PICK_WAIT: Duration = Duration::from_secs(8);
/// Where in the picture the number is asked for, one after another. A lamp
/// that hangs in the open lights nothing right behind it: the ground under
/// it is asked next, then what is beside and over it.
pub const PICK_AT: [[f32; 2]; 6] = [[0.5, 0.5], [0.5, 0.7], [0.5, 0.9], [0.25, 0.6], [0.75, 0.6], [0.5, 0.25]];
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
    /// The solo light's number, and the numbers muted.
    pub solo: Option<u32>,
    pub muted: BTreeSet<u32>,
    /// `light.skip<N>` switches waiting for the next frame: `(N, on)`.
    pub toggles: Vec<(u32, bool)>,
    pub waiting: Option<Waiting>,
    /// The tag or placement whose look is being dragged: one undo step to
    /// its end.
    pub dragging: Option<String>,
    /// The inspector's light the selection last followed.
    pub followed: Option<usize>,
    /// What the last action said.
    pub said: Option<String>,
    /// Every light of the level, as the window's last frame read them
    /// ([`super::light_hand`]).
    pub rows: Vec<Row>,
    /// What a press on the picture puts down.
    pub next: super::light_hand::Next,
    /// The press under way on the picture.
    pub grab: Option<super::light_hand::Grab>,
    /// The light tags the enabled packages add and the open map does not
    /// hold, by the id the open level places them by.
    pub(super) coming: BTreeMap<TagId, Coming>,
    /// Edits of those the level's own file is to hold, since it opened.
    pub(super) own_edits: u64,
    /// What the play copies hold of them.
    #[cfg(feature = "native")]
    pub(super) in_play: InPlay,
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

    /// Another level is about to be shown: its lights are not this one's, so
    /// none is picked, dragged or off.
    #[cfg(feature = "native")]
    pub(super) fn level_left(&mut self) {
        self.all_on();
        (self.selected, self.followed, self.said) = (None, None, None);
        (self.drag, self.grab, self.dragging) = (None, None, None);
        self.rows.clear();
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

pub(super) fn f32_of(v: &Value) -> Option<f32> {
    v.as_f64().map(|x| x as f32)
}

pub(super) fn vec3_of(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([f32_of(a.first()?)?, f32_of(a.get(1)?)?, f32_of(a.get(2)?)?])
}

/// A field's JSON (`tag_api::value`), null when the path does not resolve.
pub(super) fn field(doc: &TagDoc, tag: TagId, path: &str) -> Value {
    match tag_api::resolve(doc, tag, path) {
        Ok((at, _, f)) => tag_api::value(doc, tag, at, &f),
        Err(_) => Value::Null,
    }
}

/// The elements of the block at `path`.
pub(super) fn count(doc: &TagDoc, tag: TagId, path: &str) -> usize {
    let Ok((at, _, f)) = tag_api::resolve(doc, tag, path) else { return 0 };
    let FieldKind::Block(child) = &f.kind else { return 0 };
    doc.block(tag, at + f.offset, child).map_or(0, |(n, _)| n as usize)
}

pub(super) fn tag_id_of(doc: &TagDoc, key: &str) -> Option<TagId> {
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
    pub flare: Option<String>,
    pub flicker: Option<bool>,
    pub bake: Option<Bake>,
}

impl TagLook {
    pub fn read(doc: &TagDoc, tag: TagId) -> TagLook {
        let animated = count(doc, tag, "brightness_animation") + count(doc, tag, "colour_animation") > 0;
        TagLook::of(&|path| field(doc, tag, path), animated)
    }

    /// The look of the light tag whose fields `read` gives.
    pub(super) fn of(read: &dyn Fn(&str) -> Value, animated: bool) -> TagLook {
        let shape = read("kind").as_str().map(str::to_owned);
        let sphere = shape.as_deref().is_none_or(|s| s == "sphere");
        let bounds = read("intensity_bounds");
        TagLook {
            colour: vec3_of(&read("diffuse_colour_upper")),
            intensity: bounds.as_array().and_then(|a| a.get(1)).and_then(f32_of).or_else(|| f32_of(&bounds)),
            radius: if sphere { f32_of(&read("radius")) } else { f32_of(&read("cutoff_distance")) },
            falloff: f32_of(&read("falloff_distance")),
            cone: (!sphere).then(|| f32_of(&read("field_of_view")).map(f32::to_degrees)).flatten(),
            shape,
            gel: read("bitmap").as_str().map(str::to_owned),
            flare: read("lens_flare").as_str().map(str::to_owned),
            flicker: Some(animated),
            bake: read("default_lightmap_setting").as_str().and_then(Bake::of_tag),
        }
    }
}

/// A light placement as the open level has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The light tag its palette entry names.
    pub tag: Option<TagId>,
    pub position: [f32; 3],
    /// Its yaw, pitch and roll, in radians.
    pub turn: [f32; 3],
    /// The point it is aimed at; 0, 0, 0 for none.
    pub target: [f32; 3],
    /// Its lightmap type: 0 as its tag says ([`Bake::of_placement`]).
    pub lightmap: i64,
    /// The shape below is the light's, not its tag's.
    pub own_shape: bool,
    /// An index of [`SHAPES`].
    pub shape: i64,
    pub cutoff: f32,
    pub falloff: f32,
    /// Degrees. The row stores radians.
    pub cone: f32,
    /// The structure BSP it was placed in, when the row says.
    pub bsp: Option<u16>,
}

/// The shapes a light has, as a light tag's `kind` names them.
pub const SHAPES: [&str; 4] = ["sphere", "orthogonal", "frustum", "pyramid"];
/// Where a row has its BSP of origin (i16, -1 for none).
const ORIGIN_BSP: usize = 0x2c;

/// The open level's light placements, in its order.
pub fn placed(app: &App) -> Vec<Placed> {
    let Some(s) = app.session.scenario() else { return Vec::new() };
    let block = s.block(LIGHTS);
    (0..block.len())
        .map(|i| {
            let get = |name: &str| s.get(LIGHTS, i, name).ok();
            let int = |name: &str| get(name).and_then(Field::as_int).unwrap_or(0);
            let float = |name: &str| get(name).and_then(Field::as_f32).unwrap_or(0.0);
            Placed {
                tag: s.object_tag(LIGHTS, i).filter(|t| !t.is_none()).map(|t| t.id),
                position: get("position").and_then(Field::as_vec3).unwrap_or_default(),
                turn: get("rotation").and_then(Field::as_vec3).unwrap_or_default(),
                target: get("target point").and_then(Field::as_vec3).unwrap_or_default(),
                lightmap: int("lightmap type"),
                own_shape: int("light flags") & 1 != 0,
                shape: int("light type"),
                cutoff: float("cutoff distance"),
                falloff: float("falloff distance"),
                cone: float("field of view").to_degrees(),
                bsp: block
                    .entry(i)
                    .and_then(|e| e.get(ORIGIN_BSP..ORIGIN_BSP + 2))
                    .and_then(|b| u16::try_from(i16::from_le_bytes([b[0], b[1]])).ok()),
            }
        })
        .collect()
}

/// The way a light placed at `from` shines: at its target when it names one
/// that is ahead of it, else along the up axis of its turn, as the game has it
/// (`0x000c0520`; `new_light::facing` is the way back).
fn aim(from: [f32; 3], turn: [f32; 3], target: Option<[f32; 3]>) -> [f32; 3] {
    let ahead = scenario_edit::geometry::rotation(turn)[2];
    let Some(to) = target else { return ahead };
    let d: [f32; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let long = d.iter().map(|v| v * v).sum::<f32>().sqrt();
    let on = d.iter().zip(ahead).map(|(a, b)| a * b).sum::<f32>();
    if long > 1e-4 && on > 0.0 { d.map(|v| v / long) } else { ahead }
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

pub(super) fn key_of(doc: &TagDoc, id: TagId) -> Option<String> {
    let t = doc.tag(id)?;
    Some(::workspace::edits::key_text(&TagKey::new(t.group, &t.name)))
}

/// Every light of the open level, in the list's order: placed lights,
/// light tags, emitters, then the sun and sky.
pub fn rows(app: &mut App) -> Vec<Row> {
    let mut out = Vec::new();
    app.sync_tags();
    let live: Vec<LightInfo> = app.pairing.light_tools.inspect.lights.clone().unwrap_or_default();
    let fixtures = placed(app);
    let doc = &app.tags;
    let coming = &app.lighting_tool.coming;
    let camera = *app.session.camera();
    let drag = app.lighting_tool.drag;

    let names = |i| app.session.scenario().and_then(|s| tag_api::placement_name(s, LIGHTS, i)).map(str::to_owned);

    // Placed lights.
    for (i, f) in fixtures.iter().enumerate() {
        let held = f.tag.and_then(|id| key_of(doc, id));
        let tag_id = f.tag.filter(|_| held.is_some());
        let to_come = f.tag.filter(|_| held.is_none()).and_then(|id| coming.get(&id));
        let look = match (tag_id, to_come) {
            (Some(id), _) => TagLook::read(doc, id),
            (None, Some(c)) => c.look(),
            (None, None) => TagLook::default(),
        };
        let key = held.or_else(|| to_come.map(|c| c.key.clone()));
        let position = match drag {
            Some((d, at)) if d == i => at,
            _ => f.position,
        };
        let pick = |v: f32| (v > 0.0).then_some(v);
        let shape = if f.own_shape {
            usize::try_from(f.shape).ok().and_then(|s| SHAPES.get(s)).map(|s| (*s).to_owned())
        } else {
            look.shape.clone()
        };
        let sphere = shape.as_deref().is_none_or(|s| s == "sphere");
        // A dragged light takes its target with it.
        let target = (f.target != [0.0; 3]).then(|| std::array::from_fn(|i| f.target[i] + position[i] - f.position[i]));
        out.push(Row {
            id: format!("placed:{i}"),
            kind: Some(LightKind::Placed),
            name: names(i).unwrap_or_else(|| key.as_deref().map_or_else(|| format!("Light {i}"), short_name)),
            source: format!("light_fixtures[{i}]{}", key.as_deref().map_or(String::new(), |k| format!(" · {k}"))),
            tag: key.clone(),
            tag_id,
            placement: Some(i),
            colour: look.colour,
            intensity: look.intensity,
            // The row's cutoff is a sphere's radius too.
            radius: if f.own_shape { pick(f.cutoff) } else { look.radius },
            falloff: if f.own_shape { pick(f.falloff) } else { look.falloff },
            cone: if f.own_shape && !sphere { pick(f.cone) } else { look.cone },
            shape,
            gel: look.gel,
            flare: look.flare,
            flicker: look.flicker,
            position: Some(position),
            aim: (!sphere).then(|| aim(position, f.turn, target)),
            target,
            bake: Bake::of_placement(f.lightmap, look.bake),
            live: live.iter().filter(|l| l.placement == Some(i as i64)).map(|l| l.index).collect(),
            in_view: in_view(&camera, position),
            bsp: f.bsp,
            placed: fixtures.iter().filter(|o| o.tag == f.tag).count(),
            own_shape: f.own_shape,
            to_come: to_come.is_some(),
            read_only: key.is_none().then(|| "Its palette entry names no light tag".to_owned()),
        });
    }

    // Light tags.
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
            flare: look.flare,
            flicker: look.flicker,
            position,
            // An object's or an effect's light is drawn live; a placed
            // one is as its tag says.
            bake: look.bake.or(Some(Bake::Dynamic)),
            live: live_rows.iter().map(|l| l.index).collect(),
            in_view: live_rows.iter().any(|l| in_view(&camera, l.position)),
            placed: fixtures.iter().filter(|f| f.tag == Some(t.id)).count(),
            ..Row::default()
        });
    }

    // The light tags to come: a package's, in no map until it builds.
    for (id, c) in coming {
        let look = c.look();
        out.push(Row {
            id: format!("tag:{}", c.key.split_once(':').map_or(c.key.as_str(), |(_, p)| p)),
            kind: Some(LightKind::Tag),
            name: short_name(&c.key),
            source: format!("{} · {}", c.key, c.kept_in()),
            tag: Some(c.key.clone()),
            colour: look.colour,
            intensity: look.intensity,
            radius: look.radius,
            falloff: look.falloff,
            cone: look.cone,
            shape: look.shape,
            gel: look.gel,
            flare: look.flare,
            flicker: look.flicker,
            bake: look.bake.or(Some(Bake::Dynamic)),
            placed: fixtures.iter().filter(|f| f.tag == Some(*id)).count(),
            to_come: true,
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
    if let Some(scnr) = app.session.scenario().map(|s| s.tag) {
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
    /// `Some(None)` takes the lens flare off.
    pub flare: Option<Option<String>>,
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

/// What an edit wrote: each line `{to, path, value}` (`to` is `tag` or `level`).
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
            #[cfg(feature = "native")]
            super::Refused::Unsaved(_) => "another tool has unsaved edits: save or revert them first".to_owned(),
        });
    }
    if !drag {
        let _ = app.perform(Action::Tag(TagAction::Seal), false);
    }
    Ok(())
}

/// Ends a drag's undo step, and writes the light tag to come it changed.
pub fn seal(app: &mut App) {
    if app.lighting_tool.dragging.take().is_some() {
        app.session.seal();
        let _ = app.perform(Action::Tag(TagAction::Seal), false);
        if let Err(why) = super::new_light::keep(app) {
            app.lighting_tool.said = Some(why);
        }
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

/// The fields a look edit sets on the light tag whose fields `read` gives:
/// colour, intensity, radius, falloff, cone, gel, flare and lightmap setting.
fn look_sets(read: &dyn Fn(&str) -> Value, e: &Edit) -> Result<Vec<(String, Value)>, String> {
    let sphere = read("kind").as_str().is_none_or(|s| s == "sphere");
    let mut sets: Vec<(String, Value)> = Vec::new();
    if let Some(c) = e.colour {
        let lower = vec3_of(&read("diffuse_colour_lower"));
        let upper = vec3_of(&read("diffuse_colour_upper"));
        sets.push(("diffuse_colour_lower".into(), json!(scale_colour(lower, upper, c))));
        sets.push(("diffuse_colour_upper".into(), json!(c)));
    }
    if let Some(i) = e.intensity {
        sets.push(("intensity_bounds".into(), scale_pair(&read("intensity_bounds"), i.max(0.0))));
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
    if let Some(f) = &e.flare {
        sets.push(("lens_flare".into(), f.as_ref().map_or(Value::Null, |f| json!(f))));
    }
    if let Some(b) = e.bake {
        sets.push(("default_lightmap_setting".into(), json!(b.placement_word())));
    }
    Ok(sets)
}

const MAKE_FLICKER: &str = "a flicker is made with a new light (light.new) or in the tag's brightness animation (the tag editor's function editor)";

/// The look of `ligh` tag `tag`: its fields, and its flicker taken off.
fn tag_look(app: &mut App, tag: TagId, e: &Edit, drag: bool, wrote: &mut Wrote) -> Result<(), String> {
    let doc = &app.tags;
    let sets = look_sets(&|path| field(doc, tag, path), e)?;
    for (path, v) in sets {
        tag_set(app, tag, &path, v.clone(), drag)?;
        wrote.push(json!({"to": "tag", "path": path, "value": v}));
    }
    if e.flicker == Some(true) {
        return Err(MAKE_FLICKER.into());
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

/// [`tag_look`] of a light tag to come: its source in its package, written
/// when a drag ends.
fn coming_look(app: &mut App, tag: TagId, e: &Edit, drag: bool, wrote: &mut Wrote) -> Result<(), String> {
    let c = app.lighting_tool.coming.get_mut(&tag).ok_or("the tag is not in this map")?;
    if e.flicker == Some(true) {
        return Err(MAKE_FLICKER.into());
    }
    #[cfg(feature = "native")]
    {
        app.lighting_tool.in_play.rev += 1;
    }
    for (path, v) in look_sets(&|path| c.field(path), e)? {
        c.set(&path, &v)?;
        wrote.push(json!({"to": "tag", "path": path, "value": v}));
    }
    if e.flicker == Some(false) {
        for path in c.take_animation_off() {
            wrote.push(json!({"to": "tag", "path": path, "value": []}));
        }
    }
    if drag {
        app.lighting_tool.dragging = Some(format!("{:#x}", tag.0));
        return Ok(());
    }
    super::new_light::keep(app)
}

/// The tag to come that row `row` edits: a placement's, or its own.
fn coming_of(app: &App, row: &Row) -> Option<TagId> {
    if !row.to_come {
        return None;
    }
    super::new_light::coming_id(app, row.tag.as_deref()?)
}

/// Edits the open level as one undo step. The steps of one drag (`merge`)
/// are one.
pub(super) fn level(app: &mut App, label: String, ops: Vec<Op>, merge: Option<u64>) -> Result<(), String> {
    app.session.apply(Command { label, ops, merge }).map_err(|e| e.to_string())
}

/// The ops of an edit of placement `i`'s own fields, and what each wrote.
fn placement_ops(i: usize, row: &Row, e: &Edit) -> (Vec<Op>, Wrote) {
    let mut ops = Vec::new();
    let mut wrote = Wrote::new();
    let mut set = |field: &'static str, value: Field, shown: Value| {
        ops.push(Op::Set(SetField { block: LIGHTS, index: i, field, value }));
        wrote.push(json!({"to": "level", "path": format!("light_fixtures[{i}].{}", field.replace(' ', "_")), "value": shown}));
    };
    if let Some(p) = e.position {
        set("position", Field::Vec3(p), json!(p));
        // What it is aimed at moves with it: it points as it did.
        if let Some((target, was)) = row.target.zip(row.position) {
            let to: [f32; 3] = std::array::from_fn(|k| target[k] + p[k] - was[k]);
            set("target point", Field::Vec3(to), json!(to));
        }
    }
    if let Some(b) = e.bake {
        set("lightmap type", Field::Int(b.placement_value()), json!(b.placement_word()));
    }
    if row.own_shape {
        if let Some(f) = e.falloff {
            set("falloff distance", Field::Float(f.max(0.0)), json!(f.max(0.0)));
        }
        if let Some(r) = e.radius {
            set("cutoff distance", Field::Float(r.max(0.0)), json!(r.max(0.0)));
        }
        if let Some(c) = e.cone.filter(|_| row.own_cone()) {
            let c = c.clamp(1.0, 179.0);
            set("field of view", Field::Float(c.to_radians()), json!(c));
        }
    }
    (ops, wrote)
}

/// Edits light `id`: a tag light's look on its tag; a placement's move,
/// bake and own shape in the open level and its look on its tag; the sun's
/// colour and strength on the sky tag. Refused, saying why, for an emitter
/// and for what a kind does not have.
pub fn edit(app: &mut App, id: &str, e: &Edit, drag: bool) -> Result<Wrote, String> {
    let since = app.step_clock_now();
    let wrote = write(app, id, e, drag)?;
    // A colour is two fields of its tag, and one edit may change more.
    if !drag && wrote.len() > 1 {
        let label = id.strip_prefix("placed:").map_or_else(|| "Edit a light".to_owned(), |i| format!("Edit light {i}"));
        app.keep_together(since, label);
    }
    Ok(wrote)
}

fn write(app: &mut App, id: &str, e: &Edit, drag: bool) -> Result<Wrote, String> {
    if e.is_empty() {
        return Err("nothing to change: give colour, intensity, radius, falloff, cone, gel, flare, flicker, bake or position".into());
    }
    let row = find(app, id).ok_or_else(|| format!("no light {id} (light.list lists them)"))?;
    let mut wrote = Wrote::new();
    match row.kind() {
        LightKind::Emitter => return Err(row.read_only.unwrap_or_else(|| "an emitter is read here".into())),
        LightKind::Sun => {
            let sky = row.tag_id.ok_or("the sky tag is not in this map")?;
            let i = row.placement.unwrap_or(0);
            if e.radius.is_some() || e.falloff.is_some() || e.cone.is_some() || e.gel.is_some() || e.flare.is_some() || e.flicker.is_some() || e.position.is_some() || e.bake.is_some() {
                return Err("the sun takes colour and intensity here; its direction and time are the Sky tool's (world.sun, env.set)".into());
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
            if let Some(tag) = coming_of(app, &row) {
                coming_look(app, tag, e, drag, &mut wrote)?;
                return Ok(wrote);
            }
            let tag = row.tag_id.ok_or("the tag is not in this map")?;
            tag_look(app, tag, e, drag, &mut wrote)?;
        }
        LightKind::Placed => {
            let i = row.placement.ok_or("no placement")?;
            // A gizmo's drag moves the row the list shows. Letting go moves
            // the light.
            let mut own = e.clone();
            app.lighting_tool.drag = own.position.filter(|_| drag).map(|p| (i, p));
            if drag {
                own.position = None;
            }
            let (ops, set) = placement_ops(i, &row, &own);
            if !ops.is_empty() {
                let label = match (&own, ops.len()) {
                    (Edit { position: Some(_), .. }, 1) => format!("Move light {i}"),
                    (Edit { bake: Some(b), .. }, 1) => format!("Light {i} {}", b.label()),
                    _ => format!("Edit light {i}"),
                };
                let merge = drag.then(|| merge_key(row.tag_id.unwrap_or(TagId(0)), &format!("{i} {}", set[0]["path"])));
                level(app, label, ops, merge)?;
                wrote.extend(set);
                if drag {
                    app.lighting_tool.dragging = Some(row.id.clone());
                }
            }
            // What the placement does not have of its own is its tag's.
            let own_cone = row.own_cone();
            let look = Edit {
                colour: e.colour,
                intensity: e.intensity,
                gel: e.gel.clone(),
                flare: e.flare.clone(),
                flicker: e.flicker,
                radius: e.radius.filter(|_| !row.own_shape),
                falloff: e.falloff.filter(|_| !row.own_shape),
                cone: e.cone.filter(|_| !own_cone),
                ..Edit::default()
            };
            if look.is_empty() {
                return Ok(wrote);
            }
            if let Some(tag) = coming_of(app, &row) {
                coming_look(app, tag, &look, drag, &mut wrote)?;
            } else {
                let tag = row.tag_id.ok_or_else(|| row.read_only.clone().unwrap_or_else(|| "its tag is not in this map".into()))?;
                tag_look(app, tag, &look, drag, &mut wrote)?;
            }
        }
    }
    Ok(wrote)
}

/// Places the light of palette slot `slot` at `at` as one undo step: a copy
/// of row `like` when there is one. Answers the new row's id.
fn place(app: &mut App, like: Option<usize>, slot: &PaletteSlot, at: [f32; 3], label: String) -> Result<String, String> {
    if let Some(why) = app.session.palette_slot_refusal(slot) {
        return Err(why.to_owned());
    }
    let s = app.session.scenario().ok_or("no level is open")?;
    let n = s.block(LIGHTS).len();
    let mut entry = s.new_entry(LIGHTS, like, Some(at)).map_err(|e| e.to_string())?;
    let def = s.block(LIGHTS).def;
    // Its own palette entry, and no name: two lights never share one.
    for (name, value) in [("palette index", slot.index), ("name index", -1)] {
        let o = def.field(name).ok_or("a light has no such field")?.offset as usize;
        entry[o..o + 2].copy_from_slice(&value.to_le_bytes());
    }
    let mut ops: Vec<Op> = slot.op().into_iter().collect();
    ops.push(Op::Add { block: LIGHTS, entry });
    level(app, label, ops, None)?;
    Ok(format!("placed:{n}"))
}

/// The palette slot that places light tag `id`.
pub(super) fn slot_of(app: &App, id: TagId) -> Result<PaletteSlot, String> {
    app.palette_slot(id)
        .filter(|s| s.kind == LIGHTS)
        .ok_or_else(|| "the level's light palette does not take that tag".to_owned())
}

/// Light tag `tag` (`ligh:<path>`) of the open map, or one a package adds.
pub(super) fn light_tag(app: &mut App, tag: &str) -> Result<TagId, String> {
    app.sync_tags();
    tag_id_of(&app.tags, tag)
        .filter(|id| app.tags.tag(*id).is_some_and(|t| t.group == FourCC(*b"ligh")))
        .or_else(|| super::new_light::coming_id(app, tag))
        .ok_or_else(|| format!("{tag} is not a light tag of this map (light.list lists them)"))
}

/// Adds a placement of `tag` (`ligh:<path>`) at `at`: a copy of one of
/// its placements when there is one, else a new row, its palette entry
/// added when the palette lacks the tag. Answers the new row's id.
pub fn add(app: &mut App, tag: &str, at: [f32; 3]) -> Result<String, String> {
    let id = light_tag(app, tag)?;
    let slot = slot_of(app, id)?;
    let rows = placed(app);
    let like = rows.iter().position(|r| r.tag == Some(id));
    place(app, like, &slot, at, format!("Add light {}", rows.len()))
}

/// A copy of placement `i`, a little beside it. Answers the new row's id.
pub fn duplicate(app: &mut App, i: usize) -> Result<String, String> {
    let row = *placed(app).get(i).ok_or_else(|| format!("no placement {i}"))?;
    let slot = slot_of(app, row.tag.ok_or("its palette entry names no light tag")?)?;
    let [x, y, z] = row.position;
    place(app, Some(i), &slot, [x + 0.5, y, z], format!("Duplicate light {i}"))
}

/// Gives placement `i` another light tag (`ligh:<path>`), one undo step with
/// the palette entry it needs.
pub fn give_tag(app: &mut App, i: usize, tag: &str) -> Result<(), String> {
    let id = light_tag(app, tag)?;
    let slot = slot_of(app, id)?;
    if let Some(why) = app.session.palette_slot_refusal(&slot) {
        return Err(why.to_owned());
    }
    let set = SetField { block: LIGHTS, index: i, field: "palette index", value: Field::Int(i64::from(slot.index)) };
    let ops = slot.op().into_iter().chain([Op::Set(set)]).collect();
    level(app, format!("Light {i} is another light"), ops, None)
}

/// Deletes placement `i`: the last row takes its place in the list, as
/// with every placement.
pub fn delete(app: &mut App, i: usize) -> Result<(), String> {
    let n = placed(app).len();
    if i >= n {
        return Err(format!("no placement {i}: the level has {n}"));
    }
    if let Some(why) = app.session.remove_refusal(LIGHTS) {
        return Err(why.to_owned());
    }
    level(app, format!("Delete light {i}"), vec![Op::Remove { block: LIGHTS, index: i }], None)?;
    if app.session.selected() == Some((LIGHTS, i)) {
        app.session.select(None);
    }
    let tool = &mut app.lighting_tool;
    if tool.selected.as_deref() == Some(format!("placed:{i}").as_str()) {
        tool.selected = None;
    } else if tool.selected.as_deref() == Some(format!("placed:{}", n - 1).as_str()) {
        tool.selected = Some(format!("placed:{i}"));
    }
    Ok(())
}

impl App {
    /// The camera on a sphere, with no wall of the level in between.
    pub(super) fn framed_clear(&self, centre: [f32; 3], radius: f32) -> scenario_edit::geometry::Camera {
        use scenario_edit::geometry::{Ray, dot, sub};
        crate::camera::frame_sphere_clear(self.session.camera(), centre, radius, |dir| {
            let away = sub(self.session.surface_hit(&Ray { origin: centre, dir })?, centre);
            Some(dot(away, away).sqrt())
        })
    }
}

/// Brings the World's camera round to the light, where no wall is in the way.
pub fn frame(app: &mut App, row: &Row) -> Result<(), String> {
    let (centre, radius) = row.frame_sphere().ok_or("it has no place in the level to frame")?;
    let to = app.framed_clear(centre, radius);
    let camera = app.session.camera_mut();
    *camera = to;
    camera.exact = None;
    Ok(())
}

/// Solos or mutes `row`: frames it, then picks at [`PICK_AT`] once the
/// game has come round read its number, and the switches go out.
pub fn switch(app: &mut App, row: &Row, ask: Switch, now: Instant) -> Result<(), String> {
    if !app.pairing.has_game() {
        return Err("no game is paired: solo and mute switch the game's lights".into());
    }
    let position = row.position.ok_or("it has no place to find it by")?;
    frame(app, row)?;
    app.lighting_tool.waiting = Some(Waiting { ask, id: row.id.clone(), position, pick_at: now + PICK_DELAY, asked: false, tried: 0, until: now + PICK_WAIT });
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
            inspect.pick(PICK_AT[w.tried.min(PICK_AT.len() - 1)], false);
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
    if found.is_none() && w.tried + 1 < PICK_AT.len() {
        app.lighting_tool.waiting = Some(Waiting { asked: false, tried: w.tried + 1, ..w });
        return;
    }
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
#[cfg(feature = "native")]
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
