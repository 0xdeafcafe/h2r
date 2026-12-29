//! The Model tab of `hlmt`, `mode`, `bipd`, `vehi` and `weap` tags
//! (docs/apps/studio/model-tab.md): the model drawn with one permutation
//! per region, the `hlmt`'s variants read and written, and the model's
//! animations played on it. The screen (`ui::screens::model`) and the
//! agent API (`model.setup.*`, `anim.play`, `anim.sample`) share the
//! state here ([`ModelView`]), so what one sets the other shows.
//!
//! - **Reading.** The tag resolves to its render model, `hlmt` and graph
//!   ([`Target`]); the render model is read once ([`Pickable`]) and drawn
//!   again only for a changed pick. Variants are read from the Tags tool's
//!   document, edits included, so a saved variant shows at once.
//! - **Picks.** A region draws, in order: the permutation the user chose
//!   (or nothing, when hidden), else the shown variant's likeliest
//!   available choice (including an explicitly hidden region), else the
//!   first permutation of a region the variant leaves out.
//! - **Writing.** Save, New, Delete and Rename change the `hlmt`'s
//!   `variants` block through the tag editor's own commands
//!   ([`tag_api::set_field`], [`tag_api::block`]) as one undo step
//!   ([`App::tag_step`]). Save writes the regions picked over the variant
//!   and no other: the pick is drawn every time, and the region's other
//!   choices stay at no chance ([`write_picks`]). Copy keeps every choice,
//!   chance and damage state.
//! - **Posing.** [`App::model_view_pose`] samples the chosen animation
//!   ([`player::Chain`]), adds an overlay at a weight with the engine's
//!   scaled-add rule, pins the root nodes when root motion is off, and
//!   composes the nodes up the render model's tree
//!   ([`scenario_edit::native_view::posed_nodes`]).
//! - **Drawing.** Textured is the native object renderer
//!   ([`preview::render_posed`]); Shaded and Wireframe are drawn on the CPU
//!   ([`raster`]) from the skinned vertices, so they draw on any machine;
//!   bones and markers are overlays from the posed node matrices.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use geometry_edit::mesh_edit::Mesh;
use map::{FourCC, TagId};
use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::posed_nodes;
use scenario_edit::native_view::preview::{self, Matrix, ModelMarker, ModelRegion, Pickable, Piece, SectionEdit};
use serde_json::{Value, json};
use tags::anim_sample::NodeDefault;
use tags::object::Context;

use self::reading::{Build, ReadSource, Way};
use super::anim::player::{self, Chain, Entry};
use super::anim::{GraphKey, Transport};
use super::art_reads::is_reading;
use super::model_damage::hit::{Blow, Hurt};
use super::model_damage::plan::{Plan, State};
use super::tag_doc::{BlockOp, TagAction, TagDoc};
use super::tag_structure::{self, Command, Op};
use super::{App, tag_api};
use crate::fields::reference::datum;

pub mod bench;
pub(crate) mod blank;
pub mod bright;
pub(crate) mod bumps;
pub mod depth;
mod drives;
pub mod fitted;
pub(crate) mod framing;
pub(crate) mod laid;
pub mod looks;
pub mod own_health;
pub mod pick;
pub mod raster;
mod reading;
pub(crate) mod shape;
pub mod users;
pub(crate) mod wearers;
mod worn;
pub(crate) mod wrap_edit;
mod wrap_far;
pub(crate) mod wrap_held;
mod wrap_own;
pub(crate) mod wrap_paint;
mod wrap_pins;

pub(crate) use worn::Painting;

/// The groups whose edits change how a model is drawn where nothing else
/// tells of them: a material, its pictures, and the model's own list of
/// materials.
const DRAWN: [[u8; 4]; 3] = [*b"shad", *b"bitm", *b"mode"];

/// The groups the Model tab is a view of.
pub const GROUPS: [FourCC; 5] = [
    FourCC(*b"hlmt"),
    FourCC(*b"mode"),
    FourCC(*b"bipd"),
    FourCC(*b"vehi"),
    FourCC(*b"weap"),
];

/// How the model's surface is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shading {
    /// The native object renderer with the base maps.
    #[default]
    Textured,
    /// Grey faces lit from the eye, drawn on the CPU.
    Shaded,
    /// The triangles' edges, drawn on the CPU.
    Wireframe,
}

impl Shading {
    pub const ALL: [Self; 3] = [Self::Textured, Self::Shaded, Self::Wireframe];

    pub fn id(self) -> &'static str {
        match self {
            Self::Textured => "textured",
            Self::Shaded => "shaded",
            Self::Wireframe => "wireframe",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Textured => "Textured",
            Self::Shaded => "Shaded",
            Self::Wireframe => "Wireframe",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// The camera's preset views. The model faces +x, +z is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    ThreeQuarter,
    Front,
    Back,
    Left,
    Right,
    Top,
}

impl Preset {
    pub const ALL: [Self; 6] = [Self::ThreeQuarter, Self::Front, Self::Back, Self::Left, Self::Right, Self::Top];

    pub fn id(self) -> &'static str {
        match self {
            Self::ThreeQuarter => "three_quarter",
            Self::Front => "front",
            Self::Back => "back",
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ThreeQuarter => "Three-quarter",
            Self::Front => "Front",
            Self::Back => "Back",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Top => "Top",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    /// The one an orbit looks from, when it is one.
    pub fn of(orbit: &Orbit) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.angles() == (orbit.yaw, orbit.pitch))
    }

    /// Yaw and pitch, radians: yaw 0 looks along -x (at the model's
    /// front), a positive pitch looks down.
    pub fn angles(self) -> (f32, f32) {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Self::ThreeQuarter => (0.8, 0.35),
            Self::Front => (0.0, 0.08),
            Self::Back => (PI, 0.08),
            Self::Left => (FRAC_PI_2, 0.08),
            Self::Right => (-FRAC_PI_2, 0.08),
            Self::Top => (0.0, 1.45),
        }
    }
}

/// The orbit the picture is seen from: a preset's angles moved by drags,
/// and a zoom on the framing distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    /// Times the distance that frames the model (1 fits it).
    pub zoom: f32,
    /// The box to frame in place of the model's: a part's.
    pub on: Option<([f32; 3], [f32; 3])>,
    /// How far what is looked at has been slid from the middle of it.
    pub moved: [f32; 3],
    /// The view after direct stage input, kept across automatic refits.
    pub(crate) held: Option<Camera>,
}

impl Default for Orbit {
    fn default() -> Self {
        Self::from(Preset::ThreeQuarter)
    }
}

impl From<Preset> for Orbit {
    fn from(p: Preset) -> Self {
        let (yaw, pitch) = p.angles();
        Self { yaw, pitch, zoom: 1.0, on: None, moved: [0.0; 3], held: None }
    }
}

impl Orbit {
    /// Look from `by` further round and up, `nearer` times as near.
    pub(crate) fn turn(&mut self, by: [f32; 2], nearer: f32) {
        self.yaw -= by[0];
        self.pitch = (self.pitch + by[1]).clamp(-1.5, 1.5);
        self.zoom = (self.zoom / nearer.max(0.01)).clamp(0.05, 20.0);
    }

    /// Slide the picture `camera` sees, `view` points wide and high, by `by`
    /// points as a drag would: what is looked at goes the other way.
    pub(crate) fn slide(&mut self, camera: &Camera, view: [f32; 2], by: [f32; 2]) {
        if by == [0.0; 2] {
            return;
        }
        let [_, right, up] = camera.basis();
        let point = 2.0 * camera.distance * (camera.fov_y * 0.5).tan() / view[1].max(1.0);
        self.moved = std::array::from_fn(|i| self.moved[i] + (up[i] * by[1] - right[i] * by[0]) * point);
    }

    /// Go to `on`, a part's box, or to all of the model, the way it is
    /// looked at now.
    pub(crate) fn go_to(&mut self, on: Option<([f32; 3], [f32; 3])>) {
        (self.on, self.zoom, self.moved, self.held) = (on, 1.0, [0.0; 3], None);
    }

    /// The camera for a picture of `size` framing the box `bounds`.
    pub fn camera(&self, bounds: ([f32; 3], [f32; 3]), size: [u32; 2]) -> Camera {
        self.camera_of(bounds, &[], size)
    }

    /// The camera for a picture of `size` that a model in the box `bounds`
    /// and reaching to `reach` fills, or the part gone to. Both are of the
    /// model at rest, so a playing animation does not move the camera.
    fn camera_of(&self, bounds: ([f32; 3], [f32; 3]), reach: &[[f32; 3]], size: [u32; 2]) -> Camera {
        fit_orbit(bounds, reach, self, *b"mode", size, 0.0)
    }
}

/// A selection to bring into view in the model tree or damage table.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PartSelection {
    pub part: Option<String>,
    pub damage_step: Option<State>,
}

/// What a press on the picture does on the Shape bench.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShapeTool {
    #[default]
    Select,
    Move,
    Turn,
    Size,
    Raise,
    Flatten,
    Smooth,
    Measure,
    Take,
}

/// What the tab shows of one tag: shared by the window and the API.
#[derive(Clone, Debug)]
pub struct ViewState {
    /// The tag it is for; another tag starts over (keeping the look).
    pub tag: Option<TagId>,
    /// Picks to apply when this tag's Model page next draws.
    pub(crate) selection_request: Option<PartSelection>,
    pub(crate) shape_tool_request: Option<ShapeTool>,
    /// The piece Wrap picks when it next draws, counted from 1.
    pub(crate) piece_request: Option<usize>,
    /// The variant shown (an index into the `hlmt`'s variants); `None` is
    /// the tag's default (an object's `default_variant`, else 0).
    pub variant: Option<usize>,
    /// Region name to the permutation chosen over the variant's; `None`
    /// hides the region.
    pub overrides: BTreeMap<String, Option<String>>,
    pub shading: Shading,
    pub bones: bool,
    pub markers: bool,
    /// What the look carries is drawn where it is fitted.
    pub fitted: bool,
    pub orbit: Orbit,
    /// The animation playing (its name in the list), none for the rest pose.
    pub animation: Option<String>,
    /// An overlay laid over it at a weight (0 to 1).
    pub overlay: Option<(String, f32)>,
    pub transport: Transport,
    /// Off pins the root nodes (no parent) at their rest translation.
    pub root_motion: bool,
    /// What the model in the picture has been hit with, and whether the
    /// picture shows it.
    pub blows: Vec<Blow>,
    pub show_damage: bool,
    /// The version the pointer is over, tried on until it leaves: a region
    /// and what it draws. Nothing is saved from it.
    pub trying: Option<(String, Option<String>)>,
    /// The shape of its parts is worked on ([`shape`]): it stands at rest.
    pub shape: bool,
    /// How its pictures lie on it is looked at ([`laid`]).
    pub wrap: bool,
    /// Of a weapon, there, the model it has in the player's hands,
    /// which it opens on ([`ViewState::in_hands`]).
    pub hands: bool,
    /// What it bumps into things with is worked on ([`bumps`]): it stands
    /// at rest.
    pub bumps: bool,
    /// The section drawn in place of another: a copy that is seen from
    /// further away, where the near one is (near, far).
    pub far: Option<(usize, usize)>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            tag: None,
            selection_request: None,
            shape_tool_request: None,
            piece_request: None,
            variant: None,
            overrides: BTreeMap::new(),
            shading: Shading::Textured,
            bones: false,
            markers: false,
            fitted: true,
            orbit: Orbit::default(),
            animation: None,
            overlay: None,
            transport: Transport {
                looping: true,
                ..Transport::default()
            },
            root_motion: true,
            blows: Vec::new(),
            show_damage: false,
            trying: None,
            shape: false,
            wrap: false,
            hands: true,
            bumps: false,
            far: None,
        }
    }
}

/// The tag's model, resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub tag: TagId,
    pub group: FourCC,
    pub hlmt: Option<TagId>,
    pub mode: TagId,
    pub graph: Option<TagId>,
    /// The variant the game starts the object with (an object's
    /// `default_variant`; 0 for an `hlmt`).
    pub default_variant: Option<usize>,
    /// The other render model of a weapon that has two: one in the player's
    /// hands, and one that everybody else sees.
    pub other: Option<TagId>,
    /// `mode` is the one in the player's hands. It has no looks, and stands
    /// at rest.
    pub hands: bool,
}

impl Target {
    /// It is a render model by itself, and no thing's.
    pub fn alone(&self) -> bool {
        self.hlmt.is_none() && !self.hands
    }

    /// The tag whose model is drawn.
    pub fn drawn(&self) -> TagId {
        if self.hands { self.mode } else { self.tag }
    }

    /// The same weapon, with the model that `named` says it has in the
    /// player's hands; that is what it shows when it `shows` that.
    fn with_hands(self, named: Option<TagId>, shows: bool) -> Self {
        match named.filter(|m| *m != self.mode) {
            Some(mode) if shows => Self { mode, other: Some(self.mode), hands: true, hlmt: None, graph: None, default_variant: None, ..self },
            other => Self { other, ..self },
        }
    }
}

/// One permutation a variant region lists.
#[derive(Clone, Debug, PartialEq)]
pub struct VariantPermutation {
    pub name: String,
    pub probability: f32,
    pub hidden: bool,
}

impl VariantPermutation {
    fn read(doc: &TagDoc, hlmt: TagId, row: &Value, v: usize, r: usize, p: usize) -> Self {
        // Match tags::object::region_choice against the edited document.
        // Only string ID zero hides the part. A named choice with index -1
        // can be unresolved, even if its displayed text looks like zero.
        let hidden = row["runtime_model_permutation_index"].as_i64() == Some(-1) && {
            let path = format!("variants[{v}].regions[{r}].permutations[{p}].permutation");
            tag_api::resolve(doc, hlmt, &path)
                .ok()
                .and_then(|(at, _, f)| doc.read(hlmt, at + f.offset, f.kind.width()))
                .is_some_and(|bytes| bytes == [0; 4])
        };
        Self {
            name: text(&row["permutation"]),
            probability: row["probability"].as_f64().unwrap_or(0.0) as f32,
            hidden,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariantRegion {
    pub region: String,
    pub model_region: i64,
    pub permutations: Vec<VariantPermutation>,
}

/// One of the `hlmt`'s variants, as the Tags tool's document holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub index: usize,
    pub name: String,
    pub regions: Vec<VariantRegion>,
    /// What it carries: a turret, a pack, a helmet.
    pub objects: Vec<Fitted>,
}

/// An object a variant fits to the model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fitted {
    /// The model's point it goes on, and its own that goes there.
    pub marker: String,
    pub child_marker: String,
    /// Its tag as `group:name`; none names nothing.
    pub object: Option<String>,
}

impl Variant {
    /// The permutation the variant draws for `region` when `has` it: the
    /// likeliest (the first of equals) the render model has. An explicit
    /// hide is passed over, so Extract still exports a part for every region.
    pub(crate) fn likeliest(&self, region: &str, has: &[String]) -> Option<&str> {
        self.best(region, |p| has.contains(&p.name)).map(|p| p.name.as_str())
    }

    /// The Model tab's choice for `region`: as [`Variant::likeliest`], but an
    /// explicit hide competes too, so it stays distinct from a region the
    /// variant leaves out (`None`).
    fn choice(&self, region: &str, has: &[String]) -> Option<&VariantPermutation> {
        self.best(region, |p| p.hidden || has.contains(&p.name))
    }

    /// The likeliest permutation of `region` that `keep` takes; the first of
    /// equals.
    fn best(&self, region: &str, keep: impl Fn(&VariantPermutation) -> bool) -> Option<&VariantPermutation> {
        let r = self.regions.iter().find(|r| r.region == region)?;
        r.permutations
            .iter()
            .filter(|p| keep(p))
            .fold(None, |best: Option<&VariantPermutation>, p| match best {
                Some(b) if b.probability >= p.probability => Some(b),
                _ => Some(p),
            })
    }
}

/// One region row of the setup.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionRow {
    pub name: String,
    pub permutations: Vec<String>,
    /// The permutation drawn; `None` when hidden.
    pub picked: Option<String>,
    /// The permutation the shown variant gives it (what Reset goes back to).
    pub variant: Option<String>,
    /// Chosen by the user over the variant.
    pub overridden: bool,
}

impl RegionRow {
    fn new(region: &ModelRegion, variant: Option<&Variant>) -> Self {
        let picked = match variant.and_then(|v| v.choice(&region.name, &region.permutations)) {
            Some(p) if p.hidden => None,
            Some(p) => Some(p.name.clone()),
            None => region.permutations.first().cloned(),
        };
        Self {
            name: region.name.clone(),
            permutations: region.permutations.clone(),
            variant: picked.clone(),
            picked,
            overridden: false,
        }
    }
}

/// The tag's model setup: `model.setup.read`'s answer, the Model Setup
/// panel's rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub target: Target,
    pub variants: Vec<Variant>,
    /// The variant shown, when the model has any.
    pub variant: Option<usize>,
    pub regions: Vec<RegionRow>,
    pub nodes: usize,
    /// The `hlmt`'s own regions, in its order (what Save writes by).
    pub(super) hlmt_regions: Vec<String>,
}

impl Setup {
    /// The picks to draw: every region, its row's permutation or none.
    pub fn picks(&self) -> Vec<(String, Option<String>)> {
        self.regions.iter().map(|r| (r.name.clone(), r.picked.clone())).collect()
    }
}

/// A variant or pick change (`model.setup.set`, the Model Setup panel).
#[derive(Clone, Debug, PartialEq)]
pub enum SetupEdit {
    /// Show variant `index` (none: the default) and drop the overrides.
    Select(Option<usize>),
    /// Draw `permutation` for `region` (none hides it).
    Pick { region: String, permutation: Option<String> },
    /// Show or hide `region`, keeping its pick.
    Show { region: String, visible: bool },
    /// Drop every override: the variant's picks again.
    Reset,
    /// Write the regions picked over the variant into variant `index`, one
    /// undo step. Its other regions, and the picked ones' other choices,
    /// stay in it.
    Save { index: usize },
    /// Add a variant named `name` that draws exactly the picture (one undo
    /// step for the variant, a second for its picks, when the tag document
    /// lets its regions grow).
    New { name: String },
    /// Copy variant `index` as `name`, with every choice, chance, damage
    /// state and child object, one undo step. Refused, with nothing
    /// changed, where the copy has no room.
    Copy { index: usize, name: String },
    /// Give `permutation` (none: draw nothing) the chance `probability`
    /// among the choices of variant `index` for `region`, one undo step.
    Chance { index: usize, region: String, permutation: Option<String>, probability: f32 },
    Delete { index: usize },
    Rename { index: usize, name: String },
    /// Copy the variant shown as `name` and write what the picture shows
    /// into it, damage with it: one undo step.
    Keep { name: String },
    /// Variant `index` always draws `permutation` (none: nothing) for
    /// `region`, its other choices kept at no chance. One undo step.
    Wear { index: usize, region: String, permutation: Option<String> },
    /// [`Self::Wear`] for several at once, one undo step for all.
    Dress(Vec<Garment>),
    /// Variant `index` carries `object` (a tag as `group:name`) on the
    /// point `marker`, or nothing there. One undo step.
    Fit { index: usize, marker: String, object: Option<String> },
    /// The object starts as variant `index` (its `default_variant`).
    Usual { index: usize },
}

/// What one variant always draws for one region; none draws nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Garment {
    pub index: usize,
    pub region: String,
    pub permutation: Option<String>,
}

/// The posed model the tab draws.
pub struct Posed {
    pub piece: Arc<Piece>,
    /// Node matrices in model space, model node order.
    pub nodes: Vec<Matrix>,
    pub parents: Vec<i16>,
    /// What the look carries, where it is.
    pub things: Vec<fitted::Thing>,
    /// The rest pose's bounds, what it carries with it: the framing.
    pub bounds: ([f32; 3], [f32; 3]),
    /// The points of the same that stand out furthest: how much of the
    /// picture it fills.
    pub reach: Vec<[f32; 3]>,
    /// Visible skinned vertices shared by the framing and the floor.
    pub(crate) visible: std::sync::OnceLock<Vec<[f32; 3]>>,
    pub sphere: ([f32; 3], f32),
    pub markers: Vec<(String, Matrix)>,
    /// The animation sampled, and the frame.
    pub entry: Option<Entry>,
    pub frame: f32,
    pub notes: Vec<String>,
}

/// What was read for the tag, kept between frames.
struct Source {
    key: GraphKey,
    /// The level it was read of ([`Session::world_rev`](scenario_edit::Session::world_rev)):
    /// one opened again can have the shape a package keeps of it.
    level: u64,
    /// The model the weapon names for the player's hands, and whether that
    /// was asked for.
    hands: (Option<TagId>, bool),
    target: Target,
    /// What parts are made of, held by the thread that makes one.
    pickable: Arc<Mutex<Pickable>>,
    /// How many sections and bones it has.
    sections: usize,
    nodes: usize,
    /// Which read of a model it is, and how often what was made of it was let
    /// go since.
    serial: u64,
    turn: u64,
    regions: Vec<ModelRegion>,
    markers: Vec<ModelMarker>,
    /// The revision of the tags `markers` are of ([`App::model_marks`]).
    marked: Option<u64>,
    /// The graph chain, and how many session documents it listed.
    chain: Option<(usize, Result<Chain, String>)>,
    /// What was painted on the level's pictures when it was read, and what
    /// was edited of the tags it is drawn by ([`App::edits_now`]).
    painted: (Vec<(TagId, u64)>, u64),
    /// The piece last built.
    built: Option<Built>,
    /// The parts built one by one ([`App::model_parts`]).
    parts: HashMap<pick::Worn, Result<Arc<Piece>, String>>,
    /// The things a look carries, by the tag and its own point, with what
    /// was said of each.
    hung: HashMap<(String, String), (Result<fitted::Pieces, String>, Vec<String>)>,
}

impl Source {
    /// The parts made of it one by one are others now.
    fn let_go(&mut self) {
        self.parts.clear();
        self.turn += 1;
    }
}

/// A model's box, and its points that stand out furthest.
type Framing = (([f32; 3], [f32; 3]), Arc<[[f32; 3]]>);

/// A built piece and what it was built from.
struct Built {
    picks: Vec<(String, Option<String>)>,
    /// The open section meshes laid over the map's ([`same_meshes`]).
    meshes: Vec<(usize, Arc<Mesh>)>,
    /// What those meshes change.
    edits: Vec<SectionEdit>,
    /// What is drawn of them, when one can't be: its last shape that could.
    drawn: Option<Vec<SectionEdit>>,
    far: Option<(usize, usize)>,
    piece: Result<Arc<Piece>, String>,
    /// What of the unsaved geometry the picture shows, and what it cannot.
    notes: Vec<String>,
    /// The bounds the camera frames, and the points that stand out: kept
    /// while only the geometry changes, so an edit does not move the view.
    framing: Option<Framing>,
}

/// Whether `a` and `b` are the same sections' same meshes.
fn same_meshes(a: &[(usize, Arc<Mesh>)], b: &[(usize, Arc<Mesh>)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1))
}

/// Whether the run of `len` bytes from `at` meets one of `ranges`, which are
/// in order, each to its end.
fn inside(ranges: &[(u64, u64)], (at, len): (u64, u64)) -> bool {
    let next = ranges.partition_point(|(_, end)| *end <= at);
    ranges.get(next).is_some_and(|(start, _)| *start < at + len)
}

/// The tab's state and caches (`App::model_view`).
#[derive(Default)]
pub struct ModelView {
    /// The user's choice for offline asset pictures.
    pub backdrop: super::pose_background::Backdrop,
    pub state: ViewState,
    source: Option<Source>,
    /// Counts the models read.
    reads: u64,
    /// What is read of one on a thread.
    #[cfg(feature = "native")]
    aside: reading::Aside,
    /// [`App::edits_now`] of the tags, by the map and its document's count.
    edits: Option<((u64, Option<String>), u64)>,
    /// The render model a weapon names for the player's hands, with the tags
    /// as they were.
    hands: Option<((GraphKey, u64), Option<TagId>)>,
    setup: Option<((GraphKey, u64, Option<usize>), Result<Setup, String>)>,
    /// The damage of the variant shown, as the document holds it.
    plan: Option<((TagId, u64, Option<usize>), Result<Arc<Plan>, String>)>,
    /// The blows played on that plan.
    hurt: Option<(Arc<Plan>, Vec<Blow>, Arc<Hurt>)>,
    shaping: shape::Shaping,
    /// How the way a picture lies is looked at.
    pub wearing: bench::Wearing,
    bumps: bumps::Kept,
    wraps: wrap_edit::Wraps,
    /// The mesh file that is looked at, and the thing it is for
    /// (`app::mesh_model`).
    pub(crate) mesh: Option<(TagId, crate::app::mesh_model::Reading)>,
    /// What is put together, and the thing it is for (`app::model_build`).
    pub(crate) build: Option<(TagId, crate::app::model_build::Body)>,
    /// The thing the page's picker was opened to find one for.
    #[cfg(not(feature = "native"))]
    pub(crate) mesh_for: Option<TagId>,
}

/// What the picture says while it shows geometry that is not saved.
pub(crate) const UNSAVED: &str = "Showing unsaved geometry edits";

impl ModelView {
    /// The tags are read afresh: what was hit, tried on and picked was of the
    /// ones before, also where the next has the same id.
    pub(crate) fn forget_state(&mut self) {
        self.state.tag = None;
        self.state.blows.clear();
        self.state.overrides.clear();
        self.state.trying = None;
    }

    /// The state for `tag`: another tag's starts over, keeping the look.
    pub fn state_for(&mut self, tag: TagId) -> &mut ViewState {
        if self.state.tag != Some(tag) {
            let keep = (self.state.shading, self.state.bones, self.state.markers, self.state.orbit, self.state.fitted);
            self.state = ViewState {
                tag: Some(tag),
                shading: keep.0,
                bones: keep.1,
                markers: keep.2,
                // From the same side, and all of it.
                orbit: Orbit { yaw: keep.3.yaw, pitch: keep.3.pitch, ..Orbit::default() },
                fitted: keep.4,
                ..ViewState::default()
            };
        }
        &mut self.state
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// The `hlmt`'s variants and region names from the Tags tool's document.
pub(crate) fn read_variants(doc: &TagDoc, hlmt: TagId) -> Result<(Vec<Variant>, Vec<String>), String> {
    let tag = tag_api::read_tag(doc, hlmt)?;
    let fields = &tag["fields"];
    let rows = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let regions = rows(&fields["regions"]).iter().map(|r| text(&r["name"])).collect();
    let variants = rows(&fields["variants"])
        .iter()
        .enumerate()
        .map(|(index, v)| Variant {
            index,
            name: text(&v["name"]),
            regions: rows(&v["regions"])
                .iter()
                .enumerate()
                .map(|(ri, r)| VariantRegion {
                    region: text(&r["region"]),
                    model_region: r["model_region"].as_i64().unwrap_or(-1),
                    permutations: rows(&r["permutations"])
                        .iter()
                        .enumerate()
                        .map(|(pi, p)| VariantPermutation::read(doc, hlmt, p, index, ri, pi))
                        .collect(),
                })
                .collect(),
            objects: rows(&v["objects"])
                .iter()
                .map(|o| Fitted {
                    marker: text(&o["parent_marker"]),
                    child_marker: text(&o["child_marker"]),
                    object: o["object"].as_str().map(str::to_owned),
                })
                .collect(),
        })
        .collect();
    Ok((variants, regions))
}

/// `tag`'s model: an object's through its `hlmt` (a collection's first
/// entry), an `hlmt`'s own, a `mode` with the first `hlmt` that draws it.
pub(crate) fn resolve(ctx: &Context, tag: TagId) -> Result<Target, String> {
    let group = ctx.catalog.get(tag).ok_or("no such tag")?.group;
    let from_hlmt = |hlmt: TagId, default_variant: Option<usize>| -> Result<Target, String> {
        let r = ctx
            .resolve_model(hlmt, tags::StringId(0))
            .map_err(|e| e.to_string())?;
        let mode = r.render_model.ok_or("the hlmt names no render model")?.id;
        Ok(Target {
            tag,
            group,
            hlmt: Some(hlmt),
            mode,
            graph: r.animation.map(|a| a.id),
            default_variant: default_variant.or(r.variant.index()),
            other: None,
            hands: false,
        })
    };
    match &group.0 {
        b"hlmt" => from_hlmt(tag, None),
        b"mode" => {
            let user = ctx
                .catalog
                .tags
                .values()
                .filter(|t| t.group.0 == *b"hlmt")
                .filter_map(|t| {
                    let r = ctx.resolve_model(t.id, tags::StringId(0)).ok()?;
                    (r.render_model.as_ref()?.id == tag).then_some((t.name.clone(), t.id, r.animation.map(|a| a.id)))
                })
                .min_by(|a, b| a.0.cmp(&b.0));
            Ok(Target {
                tag,
                group,
                hlmt: None,
                mode: tag,
                graph: user.and_then(|u| u.2),
                default_variant: None,
                other: None,
                hands: false,
            })
        }
        _ => {
            let (_, model) = scenario_edit::object_collision::resolve(ctx, tag)?;
            let model = model.ok_or("the object names no model (obje.model is null)")?;
            from_hlmt(model.id, model.variant.index())
        }
    }
}

/// The render model weapon `tag` has in the player's hands: the first that
/// its players' entries name.
fn in_hands(doc: &TagDoc, tag: TagId) -> Option<TagId> {
    doc.tag(tag).filter(|t| t.group.0 == *b"weap")?;
    let read = tag_api::read_tag(doc, tag).ok()?;
    let each = read["fields"]["first_person"].as_array()?;
    each.iter().find_map(|e| tag_api::find_tag(doc, e["model"].as_str()?))
}

/// The tag the reference at `path` of `tag` names.
pub(in crate::app) fn named(doc: &TagDoc, tag: TagId, path: &str) -> Option<TagId> {
    let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
    let bytes = doc.read(tag, at + f.offset, f.kind.width())?;
    datum(&f.kind, &bytes).map(TagId).filter(|id| doc.tag(*id).is_some())
}

/// A look's own thing, with a health of its own (`own_health`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnHealth {
    pub tag: TagId,
    pub hlmt: TagId,
    /// It was not there before.
    pub made: bool,
}

/// [`resolve`] for a tag of `doc`: a copy a package adds, which the map does
/// not hold, and a thing given another model than the map file has for it,
/// have the shape and the animations of the model they name.
pub(crate) fn resolve_in(doc: &TagDoc, ctx: &Context, tag: TagId) -> Result<Target, String> {
    Way::of(doc, tag)?.target(ctx)
}

fn defaults(piece: &Piece) -> Vec<NodeDefault> {
    piece
        .skeleton
        .iter()
        .map(|n| NodeDefault {
            parent: n.parent,
            rotation: n.rotation,
            translation: n.translation,
            scale: n.scale,
        })
        .collect()
}

#[cfg_attr(test, heard_macro::heard(looks(edits_now, model_graph, model_setup, model_damage_plan, model_hurt, model_setup_saved, model_view_animations, model_view_chain_notes, model_view_pose)))]
impl App {
    /// Whether `page` shows the tag in front as a model: its own tab, or an
    /// object's Model lens.
    pub fn shows_model(&self, page: super::shell::Page) -> bool {
        use super::graph::Address;
        use super::shell::Page;
        if matches!(page, Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky) {
            return false;
        }
        let Some(link) = self.frame.chain.current() else { return false };
        let Address::Tag { key, .. } = &link.address else { return false };
        let model = crate::fields::model_view::ID;
        super::frame::kind_tab(key.group).is_some_and(|k| k.rich == Some(model) && (link.lens == k.lens || link.lens == model))
    }

    /// Reads `tag`'s model once per map: the render model, its regions and
    /// markers.
    fn model_view_source(&mut self, tag: TagId) -> Result<(), String> {
        let key = self.anim_graph_key(tag);
        let shows = self.model_view.state.tag == Some(tag) && self.model_view.state.in_hands();
        let hands = (self.model_in_hands(&key, tag), shows);
        let level = self.session.world_rev();
        if self.model_view.source.as_ref().is_some_and(|s| s.level == level && s.key == key && s.hands == hands) {
            return Ok(());
        }
        #[cfg(feature = "native")]
        if self.reads_kept_aside() {
            return self.model_source_aside(tag, (key, hands, level));
        }
        (self.model_view.source, self.model_view.setup) = (None, None);
        let shown = self.painted_shown_map()?;
        let way = Way::of(self.shown_tags(), tag);
        let read = self.disc().read(("model", u64::from(tag.0)), || ReadSource::read(shown, &way?, hands))?;
        let painted = (self.painted_now(), self.edits_now());
        self.model_source_put((key, hands, level), painted, read);
        Ok(())
    }

    /// `read` is the model the picture is of from here on.
    fn model_source_put(&mut self, (key, hands, level): (GraphKey, (Option<TagId>, bool), u64), painted: (Vec<(TagId, u64)>, u64), read: ReadSource) {
        let ReadSource { target, pickable, markers } = read;
        self.model_view.reads += 1;
        self.model_view.setup = None;
        self.model_view.source = Some(Source {
            key,
            level,
            hands,
            target,
            serial: self.model_view.reads,
            turn: 0,
            regions: pickable.regions(),
            sections: pickable.sections(),
            nodes: pickable.nodes(),
            pickable: Arc::new(Mutex::new(pickable)),
            markers,
            marked: None,
            chain: None,
            painted,
            built: None,
            parts: HashMap::new(),
            hung: HashMap::new(),
        });
    }

    /// The render model `tag`, which `key` is of, has in the player's hands.
    fn model_in_hands(&mut self, key: &GraphKey, tag: TagId) -> Option<TagId> {
        let now = (key.clone(), self.shown_tags().rev());
        if let Some((_, mode)) = self.model_view.hands.as_ref().filter(|(at, _)| *at == now) {
            return *mode;
        }
        let mode = in_hands(self.shown_tags(), tag);
        self.model_view.hands = Some((now, mode));
        mode
    }

    /// A number that changes when what is edited in the shown map's
    /// materials, bitmaps and models does, or which images a bitmap has, and
    /// not with what is painted on them ([`App::painted_now`]): what was read
    /// from [`App::painted_shown_map`] is of another map after that.
    pub(crate) fn edits_now(&mut self) -> u64 {
        let doc = self.shown_tags();
        let key = (doc.rev(), self.browsing().map(str::to_owned));
        let kept = self.model_view.edits.as_ref().filter(|(at, _)| *at == key).map(|(_, edits)| *edits);
        let edits = kept.unwrap_or_else(|| {
            let of = doc.tags().iter().filter(|t| t.size > 0 && DRAWN.contains(&t.group.0));
            let mut ranges: Vec<(u64, u64)> = of.map(|t| (u64::from(t.address), u64::from(t.address) + u64::from(t.size))).collect();
            ranges.sort_unstable();
            let mut hash = std::hash::DefaultHasher::new();
            for (at, bytes) in doc.patches().iter().filter(|(at, bytes)| inside(&ranges, (u64::from(*at), bytes.len() as u64))) {
                (at, bytes).hash(&mut hash);
            }
            hash.finish()
        });
        self.model_view.edits = Some((key, edits));
        edits ^ self.grown_now()
    }

    /// A number that changes when what the picture is drawn from does: a
    /// session document of the model's graph (a key, a port), an edit of
    /// that graph or an open section's mesh (an edit, undo or redo).
    pub fn model_view_revision(&self) -> u64 {
        let Some(source) = self.model_view.source.as_ref() else {
            return 0;
        };
        let mix = |h: u64, v: u64| h.wrapping_mul(1_000_003).wrapping_add(v);
        // The two models of a weapon can have parts of one name.
        let of = if source.target.hands { u64::from(source.target.mode.0) } else { 0 };
        let meshes = self
            .model_section_meshes(source.target.mode, source.sections)
            .iter()
            .fold(of, |h, (i, m)| mix(h, mix(*i as u64, Arc::as_ptr(m) as u64)));
        let Some(graph) = source.target.graph else {
            return meshes;
        };
        self.played_docs(graph)
            .into_iter()
            .filter_map(|(d, _)| Some((d, self.played_revision(d)?)))
            .fold(mix(meshes, self.shown_tags().draft_mark(graph)), |h, (d, r)| {
                mix(h, d.wrapping_mul(31).wrapping_add(r))
            })
    }

    /// The animation graph `tag` names: a `jmad` itself, else its model's
    /// (an `hlmt`, a render model's first `hlmt`, an object's).
    pub fn model_graph(&mut self, tag: TagId) -> Result<TagId, String> {
        if self.shown_tags().tag(tag).is_some_and(|t| t.group == FourCC(*b"jmad")) {
            return Ok(tag);
        }
        self.disc().read(("model graph", u64::from(tag.0)), || {
            let mut map = self.open_shown_map()?;
            let ctx = Context::read(&mut map).map_err(|e| format!("the map's tags: {e}"))?;
            resolve_in(self.shown_tags(), &ctx, tag)?
                .graph
                .ok_or_else(|| "the model names no animation graph".to_owned())
        })
    }

    /// `tag`'s model setup: its variants (edits included), the variant
    /// shown and each region's pick (`model.setup.read`), with the damage
    /// the picture shows and the version tried on.
    pub fn model_setup(&mut self, tag: TagId) -> Result<Setup, String> {
        let mut setup = self.model_setup_saved(tag)?;
        if self.model_view.state.show_damage && !setup.target.hands && !self.model_view.state.blows.is_empty() {
            let (plan, hurt) = self.model_hurt_of(&setup)?;
            for row in &mut setup.regions {
                let state = hurt.state(&row.name);
                let part = plan.part(&row.name).filter(|_| state != State::New);
                if let Some(v) = part.and_then(|p| p.version(row.picked.as_deref(), state))
                    && v.shows.as_ref().is_none_or(|s| row.permutations.contains(s))
                {
                    row.picked = v.shows.clone();
                }
            }
        }
        if let Some((region, shows)) = &self.model_view.state.trying
            && let Some(row) = setup.regions.iter_mut().find(|r| r.name == *region)
            && shows.as_ref().is_none_or(|s| row.permutations.contains(s))
        {
            row.picked = shows.clone();
        }
        Ok(setup)
    }

    /// The damage of `tag`'s model with the versions of the variant shown,
    /// read again when the document changes.
    pub fn model_damage_plan(&mut self, tag: TagId) -> Result<Arc<Plan>, String> {
        let setup = self.model_setup_saved(tag)?;
        self.model_plan_of(&setup)
    }

    /// The model in the picture after its blows, and the damage they were
    /// played on.
    pub fn model_hurt(&mut self, tag: TagId) -> Result<(Arc<Plan>, Arc<Hurt>), String> {
        let setup = self.model_setup_saved(tag)?;
        self.model_hurt_of(&setup)
    }

    fn model_plan_of(&mut self, setup: &Setup) -> Result<Arc<Plan>, String> {
        let hlmt = setup.target.hlmt.ok_or("a render model alone takes no damage: open its hlmt or object")?;
        let key = (hlmt, self.shown_tags().rev(), setup.variant);
        if let Some((k, plan)) = &self.model_view.plan
            && *k == key
        {
            return plan.clone();
        }
        let plan = Plan::read(self.shown_tags(), hlmt, setup.variant);
        // The same damage keeps its plan, and the hits played on it.
        let was = self.model_view.plan.take().and_then(|(_, p)| p.ok());
        let plan = plan.map(|p| was.filter(|w| **w == p).unwrap_or_else(|| Arc::new(p)));
        self.model_view.plan = Some((key, plan.clone()));
        plan
    }

    fn model_hurt_of(&mut self, setup: &Setup) -> Result<(Arc<Plan>, Arc<Hurt>), String> {
        let plan = self.model_plan_of(setup)?;
        let blows = &self.model_view.state.blows;
        if let Some((p, b, hurt)) = &self.model_view.hurt
            && Arc::ptr_eq(p, &plan)
            && b == blows
        {
            return Ok((plan, hurt.clone()));
        }
        let hurt = Arc::new(Hurt::replay(&plan, blows));
        self.model_view.hurt = Some((plan.clone(), blows.clone(), hurt.clone()));
        Ok((plan, hurt))
    }

    /// The setup as it is saved and picked, without damage or a version
    /// tried on: what an edit starts from.
    pub(super) fn model_setup_saved(&mut self, tag: TagId) -> Result<Setup, String> {
        self.model_view_source(tag)?;
        let variant = self.model_view.state_for(tag).variant;
        let key = (self.anim_graph_key(tag), self.shown_tags().rev(), variant);
        let read = match &self.model_view.setup {
            Some((k, r)) if *k == key => r.clone(),
            _ => {
                let r = self.read_setup(variant);
                self.model_view.setup = Some((key, r.clone()));
                r
            }
        };
        let mut setup = read?;
        // The overrides change every click; they are laid over the read.
        let state = &self.model_view.state;
        for row in &mut setup.regions {
            // One of the model in the player's hands can be called as a part
            // of the other is, and come in other versions.
            if let Some(o) = state.overrides.get(&row.name)
                && o.as_ref().is_none_or(|o| row.permutations.contains(o))
            {
                row.picked = o.clone();
                row.overridden = true;
            }
        }
        Ok(setup)
    }

    fn read_setup(&self, variant: Option<usize>) -> Result<Setup, String> {
        let source = self.model_view.source.as_ref().ok_or("no model read")?;
        let mut target = source.target.clone();
        let (variants, hlmt_regions) = match target.hlmt {
            Some(hlmt) if self.shown_tags().tag(hlmt).is_some() => read_variants(self.shown_tags(), hlmt)?,
            _ => (Vec::new(), Vec::new()),
        };
        if let Some(name) = looks::usual_name(self.shown_tags(), &target)
            && let Some(at) = variants.iter().position(|v| v.name == name)
        {
            target.default_variant = Some(at);
        }
        let shown = (!variants.is_empty())
            .then(|| variant.or(target.default_variant).unwrap_or(0).min(variants.len() - 1));
        let regions = source
            .regions
            .iter()
            .map(|r| RegionRow::new(r, shown.map(|i| &variants[i])))
            .collect();
        Ok(Setup {
            target,
            variants,
            variant: shown,
            regions,
            nodes: source.nodes,
            hlmt_regions,
        })
    }

    /// The section the picture draws where the near one is, once it is open
    /// (near, far).
    pub(crate) fn model_view_far(&self) -> Option<(usize, usize)> {
        self.model_view.source.as_ref()?.built.as_ref()?.far
    }


    /// The model drawn with `picks`, the unsaved geometry of its open
    /// sections, what is painted on its pictures and what is edited in its
    /// materials, built again only when one of those changes. A stroke shows
    /// once it ends.
    fn model_view_piece(&mut self, picks: &[(String, Option<String>)]) -> Result<Arc<Piece>, String> {
        let painted = (self.painted_now(), self.edits_now());
        let drawing = self.is_painting();
        let source = self.model_view.source.as_ref().ok_or("no model read")?;
        let repainted = !drawing && source.painted != painted;
        let meshes = self.model_section_meshes(source.target.mode, source.sections);
        // Until the far one is open the near one is shown.
        let far = self.model_view.state.far.filter(|(_, far)| meshes.iter().any(|(i, _)| i == far));
        if let Some(built) = &source.built
            && !repainted
            && built.picks == picks
            && built.far == far
            && same_meshes(&built.meshes, &meshes)
        {
            return built.piece.clone();
        }
        let near = far.map(|(near, _)| near);
        let mut edits = self.section_edits(source.target.mode, meshes.iter().filter(|(i, _)| near != Some(*i)));
        let unsaved = !edits.is_empty();
        if let Some((near, mesh)) = far.and_then(|(near, far)| Some((near, &meshes.iter().find(|(i, _)| *i == far)?.1))) {
            edits.push(shape::laid(near, mesh));
        }
        // A selection gives a section another mesh and the same geometry.
        if let Some(built) = self.model_view.source.as_mut().and_then(|s| s.built.as_mut())
            && !repainted
            && built.picks == picks
            && built.edits == edits
        {
            built.meshes = meshes;
            built.far = far;
            return built.piece.clone();
        }
        let framing = self
            .model_view
            .source
            .as_ref()
            .and_then(|s| s.built.as_ref())
            .filter(|b| b.picks == picks)
            .and_then(|b| b.framing.clone());
        // An edit of its shape is drawn in the frame it is made.
        #[cfg(feature = "native")]
        let aside = self.reads_kept_aside() && (repainted || self.model_view.source.as_ref().and_then(|s| s.built.as_ref()).is_none_or(|b| b.picks != picks));
        let shown = self.painted_shown_map();
        let source = self.model_view.source.as_ref().expect("read above");
        let key = source.target.tag;
        let build = shown.map(|shown| Build {
            pickable: Arc::clone(&source.pickable),
            shown,
            // It keeps the pictures it has read.
            again: repainted.then_some(source.target.mode),
            edits: edits.clone(),
            was: source.built.as_ref().map(|b| b.drawn.as_ref().unwrap_or(&b.edits).clone()).unwrap_or_default(),
            tag: key,
            picks: picks.to_vec(),
        });
        #[cfg(feature = "native")]
        let made = if aside { self.model_made_aside(&painted, far, build)? } else { build?.make(|piece| piece())? };
        #[cfg(not(feature = "native"))]
        let made = {
            let disc = self.disc();
            build?.make(|piece| disc.read(("model piece", u64::from(key.0)), piece))?
        };
        let source = self.model_view.source.as_mut().expect("read above");
        if repainted {
            source.painted = painted;
            source.let_go();
            source.hung.clear();
        }
        if source.built.as_ref().is_some_and(|b| b.edits != edits) {
            source.let_go();
        }
        let reading::Made { piece, refused, drawn } = made;
        if piece.as_ref().is_err_and(|why| is_reading(why)) {
            return piece;
        }
        let mut notes = Vec::new();
        if unsaved && edits.len() > refused.len() {
            notes.push(UNSAVED.to_owned());
        }
        notes.extend(refused);
        let framing = framing.or_else(|| piece.as_ref().ok().and_then(|p| Some((p.bounds()?, p.reach().into()))));
        source.built = Some(Built {
            picks: picks.to_vec(),
            meshes,
            edits,
            drawn,
            far,
            piece: piece.clone(),
            notes,
            framing,
        });
        piece
    }

    /// The model's graph chain, read again when its documents or a graph of
    /// it change.
    fn model_view_chain(&mut self) -> Option<&mut Result<Chain, String>> {
        let graph = self.model_view.source.as_ref()?.target.graph?;
        let docs = self.played_docs(graph).len();
        let stale = self
            .model_view
            .source
            .as_ref()
            .is_none_or(|s| {
                let edited = |c: &Result<Chain, String>| c.as_ref().is_ok_and(|c| c.stale(self));
                let reading = |c: &Result<Chain, String>| c.as_ref().is_err_and(|why| is_reading(why));
                s.chain.as_ref().is_none_or(|(n, chain)| *n != docs || edited(chain) || reading(chain))
            });
        if stale {
            let chain = self.model_chain_read(graph);
            if let Some(s) = self.model_view.source.as_mut() {
                s.chain = Some((docs, chain));
            }
        }
        self.model_view.source.as_mut()?.chain.as_mut().map(|(_, c)| c)
    }

    /// The chain read of the map. The first look at a model has it read on a
    /// thread; after an edit it is read here, so the clip that plays goes on.
    fn model_chain_read(&mut self, graph: TagId) -> Result<Chain, String> {
        #[cfg(feature = "native")]
        {
            let had = self.model_view.source.as_ref().is_some_and(|s| matches!(s.chain, Some((_, Ok(_)))));
            if !had && self.reads_kept_aside() {
                return self.model_chain_aside(graph);
            }
        }
        self.disc().read(("model graphs", u64::from(graph.0)), || Chain::read(self, graph).map_err(|e| e.to_string()))
    }

    /// Runs `f` on the model's graph chain, taken out of the cache while it
    /// runs so `f` can read the app (a session document's keys).
    fn with_chain<T>(&mut self, f: impl FnOnce(&App, &mut Chain) -> Result<T, String>) -> Result<T, String> {
        self.model_view_chain();
        let taken = self.model_view.source.as_mut().and_then(|s| s.chain.take());
        let Some((docs, chain)) = taken else {
            return Err("the model has no animation graph".into());
        };
        let (out, chain) = match chain {
            Ok(mut c) => {
                let out = f(self, &mut c);
                (out, Ok(c))
            }
            Err(e) => (Err(e.clone()), Err(e)),
        };
        if let Some(s) = self.model_view.source.as_mut() {
            s.chain = Some((docs, chain));
        }
        out
    }

    /// The animations `tag`'s model can play, its graph's and inherited
    /// ones, then session documents; empty with no graph.
    pub fn model_view_animations(&mut self, tag: TagId) -> Result<Vec<Entry>, String> {
        self.model_view_source(tag)?;
        match self.model_view_chain() {
            None => Ok(Vec::new()),
            Some(Ok(chain)) => Ok(chain.animations.clone()),
            Some(Err(e)) => Err(e.clone()),
        }
    }

    /// The notes of the chain read (a parent that did not read).
    pub fn model_view_chain_notes(&mut self, tag: TagId) -> Vec<String> {
        if self.model_view_source(tag).is_err() {
            return Vec::new();
        }
        match self.model_view_chain() {
            Some(Ok(chain)) => chain.notes.clone(),
            _ => Vec::new(),
        }
    }

    /// `tag`'s model posed as its [`ViewState`] says: the picks, the
    /// animation at the transport's frame, the overlay, root motion.
    pub fn model_view_pose(&mut self, tag: TagId) -> Result<Posed, String> {
        let setup = self.model_setup(tag)?;
        let piece = self.model_view_piece(&setup.picks())?;
        let mut state = self.model_view.state.clone();
        if state.shape || state.bumps || setup.target.hands {
            // Its points are where they are at rest.
            (state.animation, state.overlay) = (None, None);
        }
        let rest = defaults(&piece);
        let parents: Vec<i16> = rest.iter().map(|n| n.parent).collect();
        let names = piece.node_names.clone();
        let built = self.model_view.source.as_ref().and_then(|s| s.built.as_ref());
        let mut notes = built.map(|b| b.notes.clone()).unwrap_or_default();
        let framing = built.and_then(|b| b.framing.clone());
        let mut entry = None;
        let frame = state.transport.frame;
        let mut pose = player::rest(rest.len());
        if let Some(name) = state.animation.as_deref() {
            let mut files = self.shown_raw_files()?;
            let overlay = state.overlay.clone();
            let (sampled, a, over) = self.with_chain(|app, chain| {
                let mut sample = |chain: &mut Chain, at: usize| {
                    let what = ("model clip", u64::from(tag.0) << 32 | at as u64);
                    let here = chain.has(at);
                    let mut read = || chain.sample(app, &mut files, at, frame, &names).map_err(|e| e.to_string());
                    let pose = if here { read() } else { app.disc().read(what, read) };
                    if pose.as_ref().is_err_and(|why| is_reading(why)) {
                        chain.forget(at);
                    }
                    pose
                };
                let index = chain.find(name).ok_or_else(|| format!("the model has no animation {name:?}"))?;
                let sampled = sample(chain, index)?;
                let over = match &overlay {
                    Some((over, weight)) => {
                        let at = chain.find(over).ok_or_else(|| format!("the model has no overlay {over:?}"))?;
                        Some((sample(chain, at)?, weight.clamp(0.0, 1.0)))
                    }
                    None => None,
                };
                Ok((sampled, chain.animations[index].clone(), over))
            })?;
            let mut composed = if a.kind == "overlay" {
                let mut base = pose.merged(&rest).map_err(|e| e.to_string())?;
                base.add_overlay(&sampled, 1.0).map_err(|e| e.to_string())?;
                base
            } else {
                sampled.merged(&rest).map_err(|e| e.to_string())?
            };
            if let Some((o, weight)) = &over {
                composed.add_overlay(o, *weight).map_err(|e| e.to_string())?;
            }
            if a.inherited {
                notes.push(format!("{} is inherited from {}", a.name, a.graph_name));
            }
            pose = composed;
            entry = Some(a);
        }
        if !state.root_motion {
            for (node, rest) in pose.nodes.iter_mut().zip(&rest) {
                if rest.parent < 0 {
                    node.translation = rest.translation;
                    node.has_translation = true;
                }
            }
        }
        let nodes = posed_nodes(&piece.skeleton, &pose, &Matrix::IDENTITY)?;
        let framing = framing
            .or_else(|| Some((piece.bounds()?, piece.reach().into())))
            .ok_or("the model has no visible bounds")?;
        let bounds = framing.0;
        let posed_bounds = preview::posed_bounds(&piece, &nodes);
        let carried = self.model_carried(&setup, &piece, &nodes, &framing, &mut notes)?;
        let visible = if state.shading == Shading::Textured
            && !state.shape
            && !state.wrap
            && !state.bumps
            && self.shown_tags().tag(piece.mode).is_some_and(|tag| framing::sword_at_rest(&tag.name, &piece))
        {
            let mut points = Vec::new();
            framing::visible_opaque(&piece, &nodes, &mut points);
            for thing in &carried.things {
                framing::visible(&thing.piece, &thing.nodes, &mut points);
            }
            notes.push(framing::SWORD_BLADE_MISSING.to_owned());
            std::sync::OnceLock::from(points)
        } else {
            Default::default()
        };
        self.model_marks();
        let source = self.model_view.source.as_ref().expect("read above");
        let markers = source
            .markers
            .iter()
            .map(|m| (m.name.clone(), preview::posed_marker_frame(m, &nodes)))
            .collect();
        Ok(Posed {
            sphere: super::anim::sphere_of(posed_bounds.or(Some(bounds))),
            piece,
            nodes,
            parents,
            things: carried.things,
            bounds: carried.bounds,
            reach: carried.reach,
            visible,
            markers,
            entry,
            frame,
            notes,
        })
    }

    /// Takes the markers of the model that is read as its tag has them now. The
    /// map it was read of has no room yet for one that was added
    /// ([`App::open_shown_map_edited`]).
    fn model_marks(&mut self) {
        let rev = self.shown_tags().rev();
        let Some(source) = self.model_view.source.as_ref().filter(|s| s.marked != Some(rev)) else { return };
        let now = self.model_markers(source.target.mode);
        let Some(source) = self.model_view.source.as_mut() else { return };
        source.marked = Some(rev);
        if let Ok(now) = now {
            source.markers = now.into_iter().map(|m| ModelMarker { name: m.name, node: usize::from(m.bone), translation: m.at, rotation: m.turn }).collect();
        }
    }

    /// Applies a setup change to `tag`'s model; the writes are one undo
    /// step of the Tags tool. Answers what was done, for the status line.
    pub fn model_setup_edit(&mut self, tag: TagId, edit: SetupEdit) -> Result<String, String> {
        // An edit is of the model as it is, which is read here and now.
        let setup = self.inline(|app| match &edit {
            SetupEdit::New { .. } | SetupEdit::Keep { .. } => app.model_setup(tag),
            _ => app.model_setup_saved(tag),
        })?;
        let state = self.model_view.state_for(tag);
        let region = |name: &str| {
            setup
                .regions
                .iter()
                .find(|r| r.name == name)
                .ok_or_else(|| format!("the model has no region {name:?}"))
        };
        match edit {
            SetupEdit::Select(variant) => {
                if let Some(v) = variant.filter(|&v| v >= setup.variants.len()) {
                    return Err(format!("the model has {} variants, no {v}", setup.variants.len()));
                }
                state.variant = variant;
                state.overrides.clear();
                Ok(match variant.and_then(|v| setup.variants.get(v)) {
                    Some(v) => format!("showing variant {}", v.name),
                    None => "showing the default variant".to_owned(),
                })
            }
            SetupEdit::Pick { region: name, permutation } => {
                let row = region(&name)?;
                if let Some(p) = &permutation
                    && !row.permutations.contains(p)
                {
                    return Err(format!("region {name} has no permutation {p:?}"));
                }
                let said = format!("{name}: {}", permutation.as_deref().unwrap_or("hidden"));
                state.overrides.insert(name, permutation);
                Ok(said)
            }
            SetupEdit::Show { region: name, visible } => {
                let row = region(&name)?;
                let pick = if visible {
                    row.picked.as_ref().or(row.variant.as_ref()).or_else(|| row.permutations.first()).cloned()
                } else {
                    None
                };
                state.overrides.insert(name.clone(), pick);
                Ok(format!("{name} {}", if visible { "shown" } else { "hidden" }))
            }
            SetupEdit::Reset => {
                state.overrides.clear();
                Ok("the variant's picks again".to_owned())
            }
            SetupEdit::Save { index } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let v = setup.variants.get(index).ok_or_else(|| format!("no variant {index}"))?;
                if !setup.regions.iter().any(|r| r.overridden) {
                    return Ok(format!("nothing is picked over variant {}: it stays as it is", v.name));
                }
                let label = format!("save variant {}", v.name);
                let notes = self.write_variant(hlmt, index, &setup, false, label.clone())?;
                self.model_view.state.overrides.clear();
                self.model_view.state.variant = Some(index);
                Ok(said(label, notes))
            }
            SetupEdit::New { name } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let name = free_name(&setup, &name)?;
                let index = setup.variants.len();
                let label = format!("new variant {name}");
                self.tag_step(label.clone(), |app| {
                    block(app, hlmt, "variants", BlockOp::Add)?;
                    // A blank variant lists no region: every map entry is none.
                    set(app, hlmt, &format!("variants[{index}].region_map"), json!(vec![-1i64; 16]))?;
                    set(app, hlmt, &format!("variants[{index}].name"), json!(name))
                })?;
                self.model_view.state.variant = Some(index);
                // The picks are a second step, so a variant whose regions
                // have no room to go in is still made.
                let picks = self.write_variant(hlmt, index, &setup, true, format!("save variant {name}"));
                self.model_view.state.overrides.clear();
                Ok(match picks {
                    Ok(notes) => said(format!("{label} with the picks"), notes),
                    Err(why) => format!("{label}; its picks are not written: {why}"),
                })
            }
            SetupEdit::Copy { index, name } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let v = setup.variants.get(index).ok_or_else(|| format!("no variant {index}"))?;
                let name = free_name(&setup, &name)?;
                let label = format!("copy variant {} as {name}", v.name);
                let copy = Command {
                    tag: hlmt,
                    path: "variants".into(),
                    op: Op::Block(BlockOp::Duplicate(index as u32)),
                };
                let mut made = index + 1;
                self.tag_step(label.clone(), |app| {
                    let done = tag_structure::run(&mut app.tags, &copy)
                        .map_err(|e| format!("variant {} is not copied: {e}", v.name))?;
                    made = done.index.map_or(made, |i| i as usize);
                    set(app, hlmt, &format!("variants[{made}].name"), json!(name))
                })?;
                // The picks stay over the copy: the picture is the same, and
                // a Save puts them in it.
                self.model_view.state.variant = Some(made);
                Ok(label)
            }
            SetupEdit::Keep { name } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let name = free_name(&setup, &name)?;
                let Some(from) = setup.variant else {
                    return self.model_setup_edit(tag, SetupEdit::New { name });
                };
                let label = format!("new variant {name}");
                let copy = Command { tag: hlmt, path: "variants".into(), op: Op::Block(BlockOp::Duplicate(from as u32)) };
                let mut made = from + 1;
                self.tag_step(label.clone(), |app| {
                    let done = tag_structure::run(&mut app.tags, &copy)?;
                    made = done.index.map_or(made, |i| i as usize);
                    set(app, hlmt, &format!("variants[{made}].name"), json!(name))?;
                    for row in setup.regions.iter().filter(|r| r.picked != r.variant) {
                        wear(app, hlmt, made, &setup, &row.name, row.picked.as_deref(), &mut Vec::new())?;
                    }
                    Ok(())
                })?;
                let state = &mut self.model_view.state;
                state.variant = Some(made);
                state.overrides.clear();
                state.blows.clear();
                Ok(label)
            }
            SetupEdit::Wear { index, region: name, permutation } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let v = setup.variants.get(index).ok_or_else(|| format!("no variant {index}"))?;
                let row = region(&name)?;
                if let Some(p) = &permutation
                    && !row.permutations.contains(p)
                {
                    return Err(format!("region {name} has no permutation {p:?}"));
                }
                let label = format!("variant {}: {name} is {}", v.name, permutation.as_deref().unwrap_or("left off"));
                let mut notes = Vec::new();
                self.tag_step(label.clone(), |app| {
                    if wear(app, hlmt, index, &setup, &name, permutation.as_deref(), &mut notes)? {
                        return Ok(());
                    }
                    Err(notes.join("; "))
                })?;
                if setup.variant == Some(index) {
                    self.model_view.state.overrides.remove(&name);
                }
                Ok(said(label, notes))
            }
            SetupEdit::Dress(garments) => self.dress(&setup, garments),
            SetupEdit::Fit { index, marker, object } => self.fit(&setup, index, &marker, object),
            SetupEdit::Usual { index } => self.make_usual(&setup, index),
            SetupEdit::Chance { index, region: name, permutation, probability } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let v = setup.variants.get(index).ok_or_else(|| format!("no variant {index}"))?;
                let row = region(&name)?;
                if let Some(p) = &permutation
                    && !row.permutations.contains(p)
                {
                    return Err(format!("region {name} has no permutation {p:?}"));
                }
                if !(0.0..=1.0).contains(&probability) {
                    return Err(format!("a chance is 0 to 1, not {probability}"));
                }
                let label = format!(
                    "variant {}: {name} is {} at chance {probability}",
                    v.name,
                    permutation.as_deref().unwrap_or("hidden")
                );
                self.tag_step(label.clone(), |app| {
                    write_chance(app, hlmt, index, &setup, &name, permutation.as_deref(), probability)
                })?;
                Ok(label)
            }
            SetupEdit::Delete { index } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let v = setup.variants.get(index).ok_or_else(|| format!("no variant {index}"))?;
                let label = format!("delete variant {}", v.name);
                // An object that starts as a look it has not got is drawn
                // with no parts: the first one left takes over.
                let next = setup.variants.iter().find(|o| o.index != index);
                let starts = self.naming_look(&setup, index);
                self.tag_step(label.clone(), |app| {
                    block(app, hlmt, "variants", BlockOp::Remove(index as u32))?;
                    let Some(next) = next else { return Ok(()) };
                    starts.iter().try_for_each(|object| set(app, *object, "default_variant", json!(next.name)))
                })?;
                self.model_view.state.variant = None;
                self.model_view.state.overrides.clear();
                Ok(label)
            }
            SetupEdit::Rename { index, name } => {
                let hlmt = self.writable_hlmt(&setup)?;
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return Err("a variant needs a name".into());
                }
                let v = setup.variants.get(index).ok_or_else(|| format!("no variant {index}"))?;
                if v.name == name {
                    return Ok(format!("it is called {name} already"));
                }
                let name = free_name(&setup, &name)?;
                let label = format!("rename variant {index} to {name}");
                // An object names the look it starts as.
                let starts = self.naming_look(&setup, index);
                self.tag_step(label.clone(), |app| {
                    set(app, hlmt, &format!("variants[{index}].name"), json!(name))?;
                    starts.iter().try_for_each(|object| set(app, *object, "default_variant", json!(name)))
                })?;
                Ok(label)
            }
        }
    }

    /// The `hlmt` a variant edit writes: refused for a render model alone
    /// and for a map the Tags tool only browses.
    pub(crate) fn writable_hlmt(&self, setup: &Setup) -> Result<TagId, String> {
        if self.browsing().is_some() {
            return Err("the Model tab writes variants into the open level, whose World draws them: open this map in the Scenario tool to edit its variants".into());
        }
        setup
            .target
            .hlmt
            .ok_or_else(|| "a render model alone has no variants: open its hlmt or object".into())
    }

    fn write_variant(
        &mut self,
        hlmt: TagId,
        index: usize,
        setup: &Setup,
        all: bool,
        label: String,
    ) -> Result<Vec<String>, String> {
        let mut notes = Vec::new();
        self.tag_step(label, |app| {
            notes = write_picks(app, hlmt, index, setup, all)?;
            Ok(())
        })?;
        Ok(notes)
    }
}

/// `name` for a variant the model does not have yet.
fn free_name(setup: &Setup, name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a variant needs a name".into());
    }
    if setup.variants.iter().any(|v| v.name == name) {
        return Err(format!("the model already has a variant {name:?}"));
    }
    Ok(name.to_owned())
}

fn said(label: String, notes: Vec<String>) -> String {
    if notes.is_empty() {
        label
    } else {
        format!("{label} ({})", notes.join("; "))
    }
}

/// Give the look `path` is in lists of its own on the way there. Looks that
/// are alike share them on the disc, so without this a write to one look
/// changes the others (`tag_doc/own_lists.rs`).
fn own_look(app: &mut App, hlmt: TagId, path: &str) -> Result<(), String> {
    if !path.starts_with("variants[") {
        return Ok(());
    }
    app.tags.own_lists(hlmt, path).map(drop).map_err(|e| match app.tags.growth_refusal(hlmt) {
        Some(_) => "looks that are alike share this on the disc, and one can't have its own while full lists may not grow: turn on Edit > Allow growing full blocks".into(),
        None => format!("{path}: {e}"),
    })
}

pub(super) fn set(app: &mut App, hlmt: TagId, path: &str, value: Value) -> Result<(), String> {
    let action = |app: &App| tag_api::set_field(&app.tags, hlmt, path, &value).map_err(|e| format!("{path}: {e}"));
    let edit = action(app)?;
    if !path.starts_with("variants[") {
        return app.tag_edit(edit);
    }
    // What it says already needs no list of its own to say it in.
    if let TagAction::Write(w) = &edit
        && app.tags.read(hlmt, w.address, w.bytes.len() as u32).as_ref() == Some(&w.bytes)
    {
        return Ok(());
    }
    own_look(app, hlmt, path)?;
    let edit = action(app)?;
    app.tag_edit(edit)
}

pub(super) fn block(app: &mut App, hlmt: TagId, path: &str, op: BlockOp) -> Result<(), String> {
    own_look(app, hlmt, path)?;
    let action = tag_api::block(&app.tags, hlmt, path, op).map_err(|e| format!("{path}: {e}"))?;
    app.tag_edit(action)
}

/// The variant `index` as the document holds it now.
fn variant_now(app: &App, hlmt: TagId, index: usize) -> Result<Value, String> {
    let tag = tag_api::read_tag(&app.tags, hlmt)?;
    tag["fields"]["variants"]
        .get(index)
        .cloned()
        .ok_or_else(|| format!("no variant {index}"))
}

/// Where region `name` is in the `hlmt` and in the variant, an entry being
/// added when the variant leaves the region out. `None`, with a note,
/// for a region the game could not find.
pub(super) fn variant_region(
    app: &mut App,
    hlmt: TagId,
    index: usize,
    hlmt_regions: &[String],
    name: &str,
    notes: &mut Vec<String>,
) -> Result<Option<(usize, usize)>, String> {
    let base = format!("variants[{index}]");
    let Some(r) = hlmt_regions.iter().position(|n| n == name) else {
        notes.push(format!("the hlmt has no region {name}"));
        return Ok(None);
    };
    let v = variant_now(app, hlmt, index)?;
    let regions = v["regions"].as_array().cloned().unwrap_or_default();
    let mut map: Vec<i64> = v["region_map"]
        .as_array()
        .map(|a| a.iter().map(|x| x.as_i64().unwrap_or(-1)).collect())
        .unwrap_or_default();
    let listed = map
        .get(r)
        .copied()
        .filter(|&k| k >= 0 && (k as usize) < regions.len())
        .map(|k| k as usize)
        .filter(|&k| regions[k]["model_region"].as_i64() == Some(r as i64))
        .or_else(|| regions.iter().position(|x| x["region"].as_str() == Some(name)));
    let vr = match listed {
        Some(k) => k,
        None => {
            if r >= map.len() {
                notes.push(format!("{name}: the region map has no entry for region {r}"));
                return Ok(None);
            }
            block(app, hlmt, &format!("{base}.regions"), BlockOp::Add)?;
            let k = regions.len();
            set(app, hlmt, &format!("{base}.regions[{k}].region"), json!(name))?;
            set(app, hlmt, &format!("{base}.regions[{k}].model_region"), json!(r))?;
            set(app, hlmt, &format!("{base}.regions[{k}].parent_variant_index"), json!(-1))?;
            k
        }
    };
    if map.get(r).is_some_and(|&k| k != vr as i64) {
        map[r] = vr as i64;
        set(app, hlmt, &format!("{base}.region_map"), json!(map))?;
    }
    Ok(Some((r, vr)))
}

/// The choices variant `index` lists for its region `vr`.
fn choices_now(app: &App, hlmt: TagId, index: usize, vr: usize) -> Result<Vec<VariantPermutation>, String> {
    read_variants(&app.tags, hlmt)?
        .0
        .get_mut(index)
        .and_then(|v| v.regions.get_mut(vr))
        .map(|r| std::mem::take(&mut r.permutations))
        .ok_or_else(|| format!("no region {vr} in variant {index}"))
}

/// Names the choice at `path`: the permutation, and its place in the
/// `hlmt`'s region, which is what the game draws by (`0x0016dbee`,
/// docs/formats/tags/objects.md). None is the choice that draws nothing:
/// no name and -1.
pub(super) fn name_choice(app: &mut App, hlmt: TagId, path: &str, region: usize, permutation: Option<&str>) -> Result<(), String> {
    let place = match permutation {
        None => -1,
        Some(name) => {
            let tag = tag_api::read_tag(&app.tags, hlmt)?;
            let listed = tag["fields"]["regions"][region]["permutations"].as_array().cloned().unwrap_or_default();
            listed
                .iter()
                .position(|p| p["name"].as_str() == Some(name))
                .and_then(|i| i8::try_from(i).ok())
                .map(i64::from)
                .ok_or_else(|| format!("the hlmt's region has no permutation {name:?}, so the game could not draw it"))?
        }
    };
    set(app, hlmt, &format!("{path}.permutation"), json!(permutation.unwrap_or_default()))?;
    set(app, hlmt, &format!("{path}.runtime_model_permutation_index"), json!(place))
}

/// Writes the picks into variant `index`: each region picked over it, or
/// with `all` every region of the model (a new variant's). The pick is the
/// one the game draws every time; the region's other choices, their damage
/// states with them, stay in the variant at no chance. A region that is not
/// picked is not touched. A region hidden in the picture is left as the
/// variant has it (a note says so); one the `hlmt` lacks is skipped.
fn write_picks(app: &mut App, hlmt: TagId, index: usize, setup: &Setup, all: bool) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    for row in setup.regions.iter().filter(|r| all || r.overridden) {
        if row.picked.is_none() {
            notes.push(format!("{} is hidden. Its saved selection stays unchanged.", row.name));
            continue;
        }
        wear(app, hlmt, index, setup, &row.name, row.picked.as_deref(), &mut notes)?;
    }
    Ok(notes)
}

/// Makes `perm` (none: nothing) what variant `index` always draws for region
/// `name`. False, with a note, for a region the `hlmt` lacks.
fn wear(
    app: &mut App,
    hlmt: TagId,
    index: usize,
    setup: &Setup,
    name: &str,
    perm: Option<&str>,
    notes: &mut Vec<String>,
) -> Result<bool, String> {
    let Some((r, vr)) = variant_region(app, hlmt, index, &setup.hlmt_regions, name, notes)? else {
        return Ok(false);
    };
    let shown = perm.unwrap_or("nothing");
    let perms = format!("variants[{index}].regions[{vr}].permutations");
    let has = choices_now(app, hlmt, index, vr)?;
    let is_it = |p: &VariantPermutation| match perm {
        None => p.hidden,
        Some(name) => !p.hidden && p.name == name,
    };
    let slot = match has.iter().position(is_it) {
        Some(k) => k,
        // The only choice is no random one: the pick takes its place,
        // which needs no room.
        None if has.len() == 1 => {
            name_choice(app, hlmt, &format!("{perms}[0]"), r, perm)?;
            let states = variant_now(app, hlmt, index)?["regions"][vr]["permutations"][0]["states"]
                .as_array()
                .map_or(0, Vec::len);
            if states > 0 {
                notes.push(format!("{name}: its {states} damage states are the ones it had"));
            }
            0
        }
        None => {
            block(app, hlmt, &perms, BlockOp::Add).map_err(|e| {
                format!("{name} does not list {shown} among its {} choices, and another does not fit: {e}", has.len())
            })?;
            name_choice(app, hlmt, &format!("{perms}[{}]", has.len()), r, perm)?;
            has.len()
        }
    };
    for (k, p) in has.iter().enumerate().filter(|&(k, p)| k != slot && p.probability != 0.0) {
        set(app, hlmt, &format!("{perms}[{k}].probability"), json!(0.0)).map_err(|e| format!("{}: {e}", p.name))?;
    }
    set(app, hlmt, &format!("{perms}[{slot}].probability"), json!(1.0))?;
    let others = has.len() - usize::from(slot < has.len());
    if others > 0 {
        notes.push(format!(
            "{name} is always {shown}; its {others} other choice{} at no chance",
            if others == 1 { " stays" } else { "s stay" }
        ));
    }
    Ok(true)
}

/// Gives `permutation` (none: draw nothing) the chance `probability` among
/// variant `index`'s choices for `region`, listing it there when it is not.
/// The other choices keep theirs.
fn write_chance(
    app: &mut App,
    hlmt: TagId,
    index: usize,
    setup: &Setup,
    region: &str,
    permutation: Option<&str>,
    probability: f32,
) -> Result<(), String> {
    let mut notes = Vec::new();
    let (r, vr) = variant_region(app, hlmt, index, &setup.hlmt_regions, region, &mut notes)?
        .ok_or_else(|| notes.join("; "))?;
    let perms = format!("variants[{index}].regions[{vr}].permutations");
    let has = choices_now(app, hlmt, index, vr)?;
    let is_it = |p: &VariantPermutation| match permutation {
        None => p.hidden,
        Some(name) => !p.hidden && p.name == name,
    };
    let slot = has.iter().position(is_it);
    let rest = has.iter().enumerate().any(|(k, p)| Some(k) != slot && p.probability > 0.0);
    if probability == 0.0 && !rest {
        return Err(format!("{region} would have no choice left with a chance: give another one first"));
    }
    let slot = match slot {
        Some(k) => k,
        None => {
            block(app, hlmt, &perms, BlockOp::Add)?;
            name_choice(app, hlmt, &format!("{perms}[{}]", has.len()), r, permutation)?;
            has.len()
        }
    };
    set(app, hlmt, &format!("{perms}[{slot}].probability"), json!(probability))
}

/// Where a point lands in a picture: 0..1 across and down, and its
/// distance along the view (none behind the eye).
pub fn project(camera: &Camera, aspect: f32, p: [f32; 3]) -> Option<([f32; 2], f32)> {
    let uv = camera.project(p, aspect)?;
    let depth = geometry::dot(geometry::sub(p, camera.eye()), camera.forward());
    Some((uv, depth))
}

/// The bones of `posed`: each node's segment to its parent, 0..1 picture
/// coordinates, for the overlay.
pub fn bones(posed: &Posed, camera: &Camera, aspect: f32) -> Vec<([f32; 2], [f32; 2])> {
    posed
        .parents
        .iter()
        .enumerate()
        .filter_map(|(i, &p)| {
            let parent = posed.nodes.get(usize::try_from(p).ok()?)?;
            let (a, _) = project(camera, aspect, posed.nodes[i].position)?;
            let (b, _) = project(camera, aspect, parent.position)?;
            Some((a, b))
        })
        .collect()
}

/// The joints of `posed`, 0..1 picture coordinates.
pub fn joints(posed: &Posed, camera: &Camera, aspect: f32) -> Vec<[f32; 2]> {
    posed
        .nodes
        .iter()
        .filter_map(|n| project(camera, aspect, n.position).map(|(uv, _)| uv))
        .collect()
}

/// The markers of `posed` with their names, 0..1 picture coordinates.
pub fn marker_points(posed: &Posed, camera: &Camera, aspect: f32) -> Vec<(String, [f32; 2])> {
    posed
        .markers
        .iter()
        .filter_map(|(name, at)| project(camera, aspect, at.position).map(|(uv, _)| (name.clone(), uv)))
        .collect()
}

/// The background every picture of the tab clears to (the Animation
/// window's, so the two read alike).
pub const BACKGROUND: [f64; 3] = super::anim::BACKGROUND;

impl Posed {
    pub(crate) fn visible_points(&self) -> &[[f32; 3]] {
        self.visible.get_or_init(|| {
            let mut points = Vec::new();
            framing::visible(&self.piece, &self.nodes, &mut points);
            for thing in &self.things {
                framing::visible(&thing.piece, &thing.nodes, &mut points);
            }
            points
        })
    }

    pub(crate) fn visible_bounds(&self) -> framing::Bounds {
        framing::bounds(self.visible_points()).unwrap_or(self.bounds)
    }
}

pub fn camera_for(posed: &Posed, orbit: &Orbit, size: [u32; 2]) -> Camera {
    stage_camera(posed, orbit, *b"mode", size, 0.0).0
}

/// The pane camera and the bounds of the geometry the camera sees.
pub(crate) fn stage_camera(posed: &Posed, orbit: &Orbit, group: [u8; 4], size: [u32; 2], bottom: f32) -> (Camera, framing::Bounds) {
    let visible = posed.visible_bounds();
    (fit_orbit(visible, posed.visible_points(), orbit, group, size, bottom), visible)
}

fn fit_orbit(visible: framing::Bounds, points: &[[f32; 3]], orbit: &Orbit, group: [u8; 4], size: [u32; 2], bottom: f32) -> Camera {
    let bounds = orbit.on.unwrap_or(visible);
    if let Some(camera) = orbit.held {
        return framing::clipped(camera, visible);
    }
    let angle = if (orbit.yaw, orbit.pitch) == Preset::ThreeQuarter.angles() {
        framing::angles(group, bounds)
    } else {
        [orbit.yaw, orbit.pitch]
    };
    let points = if orbit.on.is_some() { &[] } else { points };
    let mut camera = framing::fit(bounds, points, angle, size, bottom);
    camera.exact = None;
    camera.distance *= orbit.zoom.clamp(0.05, 20.0);
    camera.target = std::array::from_fn(|i| camera.target[i] + orbit.moved[i]);
    framing::clipped(camera, visible)
}

/// Textured: the posed model by the native object renderer, with light or
/// not `lit`.
pub fn textured(device: &wgpu::Device, queue: &wgpu::Queue, posed: &Posed, camera: &Camera, size: [u32; 2], lit: bool) -> wgpu::Texture {
    textured_on(device, queue, posed, camera, size, lit, super::pose_background::Backdrop::Plain)
}

pub(crate) fn textured_on(device: &wgpu::Device, queue: &wgpu::Queue, posed: &Posed, camera: &Camera, size: [u32; 2], lit: bool, backdrop: super::pose_background::Backdrop) -> wgpu::Texture {
    let body = preview::Posed {
        piece: &posed.piece,
        nodes: &posed.nodes,
        sphere: posed.sphere,
    };
    let things = posed.things.iter().map(|t| preview::Posed { piece: &t.piece, nodes: &t.nodes, sphere: t.sphere });
    let all: Vec<_> = std::iter::once(body).chain(things).collect();
    let (colour, depth) = preview::render_posed_targets(device, queue, &all, camera, size, BACKGROUND, lit);
    if backdrop == super::pose_background::Backdrop::Grid {
        let bounds = Some(posed.visible_bounds());
        super::pose_backdrop_gpu::over_grid(device, queue, &colour, &depth, camera, bounds, BACKGROUND)
    } else {
        colour
    }
}

/// The picture of `posed` as `state` shows it, as RGBA (`anim.sample`,
/// the window's Shaded and Wireframe): Textured on `gpu` when there is one
/// (else Shaded, and a note says so), the overlays drawn in. Not `lit`,
/// Textured has no light; Shaded's shading is the model's shape and stays.
pub fn picture(
    posed: &Posed,
    state: &ViewState,
    size: [u32; 2],
    lit: bool,
    gpu: Option<(&wgpu::Device, &wgpu::Queue)>,
    notes: &mut Vec<String>,
) -> raster::Canvas {
    let camera = camera_for(posed, &state.orbit, size);
    let mut canvas = match (state.shading, gpu) {
        (Shading::Textured, Some((device, queue))) => {
            let texture = textured(device, queue, posed, &camera, size, lit);
            #[cfg(feature = "native")]
            let read = crate::headless::read_texture(device, queue, &texture);
            // A page reads no picture back in the frame it is drawn in.
            #[cfg(not(feature = "native"))]
            let read = Err::<Vec<u8>, _>(anyhow::anyhow!("not in the browser"));
            match read {
                Ok(rgba) => raster::Canvas::over([texture.width(), texture.height()], rgba),
                Err(e) => {
                    notes.push(format!("the textured picture did not read back ({e:#}): drawn shaded"));
                    shaded(posed, &camera, size, false)
                }
            }
        }
        (Shading::Textured, None) => {
            notes.push("no renderer here: drawn shaded".into());
            shaded(posed, &camera, size, false)
        }
        (Shading::Shaded, _) => shaded(posed, &camera, size, false),
        (Shading::Wireframe, _) => shaded(posed, &camera, size, true),
    };
    raster::overlays(&mut canvas, posed, &camera, state.bones, state.markers);
    canvas
}

/// Shaded or Wireframe on the CPU.
pub fn shaded(posed: &Posed, camera: &Camera, size: [u32; 2], wire: bool) -> raster::Canvas {
    let mut canvas = raster::Canvas::new(size, BACKGROUND);
    raster::surface(&mut canvas, &posed.piece, &posed.nodes, camera, wire);
    for thing in &posed.things {
        raster::surface(&mut canvas, &thing.piece, &thing.nodes, camera, wire);
    }
    canvas
}

/// The JSON of a setup (`model.setup.read`).
pub fn setup_json(app: &App, setup: &Setup) -> Value {
    let name = |id: Option<TagId>| {
        id.and_then(|id| app.shown_tags().tag(id)).map(|t| {
            format!("{}:{}", tags::defs::fourcc_text(t.group), t.name)
        })
    };
    json!({
        "tag": name(Some(setup.target.tag)),
        "hlmt": name(setup.target.hlmt),
        "mode": name(Some(setup.target.mode)),
        "graph": name(setup.target.graph),
        "variant": setup.variant,
        "default_variant": setup.target.default_variant,
        "variants": setup.variants.iter().map(|v| json!({
            "index": v.index,
            "name": v.name,
            "regions": v.regions.iter().map(|r| json!({
                "region": r.region,
                "permutations": r.permutations.iter().map(|p| json!({"name": p.name, "probability": p.probability, "hidden": p.hidden})).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "objects": v.objects.iter().map(|o| json!({"marker": o.marker, "object": o.object})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "regions": setup.regions.iter().map(|r| json!({
            "name": r.name,
            "permutations": r.permutations,
            "picked": r.picked,
            "visible": r.picked.is_some(),
            "variant": r.variant,
            "overridden": r.overridden,
        })).collect::<Vec<_>>(),
        "nodes": setup.nodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weapon_shows_the_one_of_its_models_that_is_asked_for() {
        let [tag, hlmt, mode, fp] = [1, 2, 3, 4].map(TagId);
        let held = Target { tag, group: FourCC(*b"weap"), hlmt: Some(hlmt), mode, graph: Some(TagId(5)), default_variant: Some(1), other: None, hands: false };
        let both = held.clone().with_hands(Some(fp), false);
        assert_eq!((both.other, both.mode, both.hands, both.drawn(), both.alone()), (Some(fp), mode, false, tag, false));
        assert_eq!(Target { other: None, ..both }, held, "nothing else of it is another");
        let hands = held.clone().with_hands(Some(fp), true);
        assert_eq!((hands.other, hands.mode, hands.hands, hands.drawn(), hands.alone()), (Some(mode), fp, true, fp, false));
        assert_eq!((hands.hlmt, hands.graph, hands.default_variant), (None, None, None));
        for named in [None, Some(mode)] {
            assert_eq!(held.clone().with_hands(named, true), held, "it has one model alone");
        }
        assert!(Target { hlmt: None, ..held }.alone());
    }

    #[test]
    fn an_edit_is_of_a_tag_it_meets() {
        let tags = [(10, 20), (30, 40)];
        let met = |at, len| inside(&tags, (at, len));
        assert!(met(10, 1) && met(19, 4) && met(25, 6) && met(39, 1));
        assert!(!met(0, 10) && !met(20, 10) && !met(40, 9));
    }

    fn variant(regions: &[(&str, &[(&str, f32)])]) -> Variant {
        Variant {
            index: 0,
            name: "default".into(),
            regions: regions
                .iter()
                .enumerate()
                .map(|(i, (r, perms))| VariantRegion {
                    region: (*r).into(),
                    model_region: i as i64,
                    permutations: perms
                        .iter()
                        .map(|(n, p)| VariantPermutation { name: (*n).into(), probability: *p, hidden: false })
                        .collect(),
                })
                .collect(),
            objects: Vec::new(),
        }
    }

    #[test]
    fn a_region_draws_the_likeliest_permutation_the_model_has() {
        let v = variant(&[("body", &[("base", 0.5), ("legacy", 2.0), ("gone", 9.0)])]);
        let has = vec!["base".to_owned(), "legacy".to_owned()];
        assert_eq!(v.likeliest("body", &has), Some("legacy"));
        assert_eq!(v.likeliest("arms", &has), None);
    }

    #[test]
    fn an_explicit_hide_wins_the_model_tabs_choice_but_not_extracts_pick() {
        let mut v = variant(&[("chest", &[("", 1.0), ("extra", 0.5)])]);
        v.regions[0].permutations[0].hidden = true;
        let has = vec!["extra".to_owned()];
        assert!(v.choice("chest", &has).is_some_and(|p| p.hidden));
        assert_eq!(v.likeliest("chest", &has), Some("extra"), "Extract keeps a part for the region");
        // An empty name that is not an explicit hide is not a choice the model has.
        v.regions[0].permutations[0].hidden = false;
        assert_eq!(v.choice("chest", &has).map(|p| p.name.as_str()), Some("extra"));
    }

    #[test]
    fn a_base_variant_can_skip_chest_and_pick_a_later_head_and_shoulders() {
        let mut v = variant(&[
            ("head", &[("base", 1.0)]),
            ("leftshoulder", &[("base", 1.0)]),
            ("chest", &[("", 1.0), ("extra", 0.5)]),
        ]);
        v.regions[2].permutations[0].hidden = true;
        let pick = |name: &str, perms: &[&str]| {
            let region = ModelRegion {
                name: name.into(),
                permutations: perms.iter().map(|s| (*s).to_owned()).collect(),
            };
            RegionRow::new(&region, Some(&v)).picked
        };
        assert_eq!(pick("head", &["extra", "other", "base"]).as_deref(), Some("base"));
        assert_eq!(pick("leftshoulder", &["extra", "base"]).as_deref(), Some("base"));
        assert_eq!(pick("chest", &["extra"]), None);
        assert_eq!(pick("body", &["base", "other"]).as_deref(), Some("base"));
    }

    #[test]
    fn a_slide_takes_the_model_with_it() {
        let bounds = ([-0.5; 3], [0.5; 3]);
        // Framed by its box, and by what it reaches.
        for reach in [vec![], vec![[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, -0.5, 0.0], [0.0, 0.5, 0.0]]] {
            let mut orbit = Orbit::default();
            let seen = |orbit: &Orbit| orbit.camera_of(bounds, &reach, [400, 300]);
            let at = |orbit: &Orbit| seen(orbit).project(seen(&Orbit::default()).target, 400.0 / 300.0).unwrap();
            orbit.slide(&seen(&orbit), [400.0, 300.0], [40.0, -30.0]);
            let [x, y] = at(&orbit);
            assert!((x - 0.6).abs() < 1e-3 && (y - 0.4).abs() < 1e-3, "a tenth to the right and up: {x} {y}");
            orbit.go_to(None);
            assert_eq!(orbit, Orbit::default(), "all of it again");
        }
    }

    #[test]
    fn resizing_and_switching_variants_refits_until_the_view_is_moved() {
        let vehicle = ([-3.0, -1.0, 0.0], [3.0, 1.0, 2.0]);
        let turret = (vehicle.0, [3.0, 1.0, 3.5]);
        let mut orbit = Orbit::default();
        let view = |b, o: &Orbit, size| fit_orbit(b, &[], o, *b"vehi", size, 0.0);
        let wide = view(vehicle, &orbit, [1200, 500]);
        let tall = view(vehicle, &orbit, [260, 850]);
        assert!(tall.distance > wide.distance);
        assert_ne!(view(turret, &orbit, [1200, 500]).target, wide.target);
        let dragged = framing::navigate(wide, vehicle, 2.4, [0.2, 0.0], [0.0; 2], 1.0, [0.5; 2]);
        orbit.held = Some(dragged);
        let held = view(turret, &orbit, [260, 850]);
        assert_eq!(held.eye(), dragged.eye());
        assert!((0..3).all(|i| (held.forward()[i] - dragged.forward()[i]).abs() < 1e-6));
        orbit.go_to(None);
        assert_ne!(view(turret, &orbit, [260, 850]).eye(), held.eye());
    }

    /// The next model is seen from the same side, and all of it: how near
    /// the one before was looked at is that one's.
    #[test]
    fn another_model_opens_whole() {
        let mut view = ModelView::default();
        let orbit = &mut view.state_for(TagId(1)).orbit;
        (orbit.yaw, orbit.zoom, orbit.moved) = (2.0, 6.0, [1.0; 3]);
        assert_eq!(view.state_for(TagId(1)).orbit.zoom, 6.0);
        let next = view.state_for(TagId(2)).orbit;
        assert_eq!(next, Orbit { yaw: 2.0, ..Orbit::default() });
    }

    #[test]
    fn presets_look_at_the_models_front_back_and_sides() {
        let bounds = ([-0.5; 3], [0.5; 3]);
        let eye = |p: Preset| Orbit::from(p).camera(bounds, [400, 300]).eye();
        assert!(eye(Preset::Front)[0] > 1.0, "front looks from +x");
        assert!(eye(Preset::Back)[0] < -1.0);
        assert!(eye(Preset::Left)[1] > 1.0, "left looks from +y");
        assert!(eye(Preset::Right)[1] < -1.0);
        assert!(eye(Preset::Top)[2] > 1.0);
        for p in Preset::ALL {
            assert_eq!(Preset::parse(p.id()), Some(p));
        }
        for s in Shading::ALL {
            assert_eq!(Shading::parse(s.id()), Some(s));
        }
    }

    #[test]
    fn a_mesh_replaced_by_an_edit_or_undo_is_stale() {
        let mesh = Arc::new(Mesh::default());
        let built = vec![(0, mesh.clone())];
        assert!(same_meshes(&built, &[(0, mesh.clone())]));
        assert!(!same_meshes(&built, &[(0, Arc::new(Mesh::default()))]));
        assert!(!same_meshes(&built, &[(1, mesh)]));
        assert!(!same_meshes(&built, &[]));
    }

    #[test]
    fn another_tag_starts_over_but_keeps_the_look() {
        let mut view = ModelView::default();
        let a = view.state_for(TagId(1));
        a.shading = Shading::Wireframe;
        a.animation = Some("combat:idle".into());
        let b = view.state_for(TagId(2));
        assert_eq!(b.shading, Shading::Wireframe);
        assert_eq!(b.animation, None);
    }
}
