//! A material of the disc: what its tag says, the look of it the preview
//! draws, and it as nodes to read (docs/apps/studio/design/material.md).
//! The look is read on a worker for each change of the tag; the last one
//! stays until the next is in.

use std::collections::BTreeMap;

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::Lighting;
use scenario_edit::native_view::preview::{MaterialPreview, MaterialSurface, Shape, material_draws};
use crate::app::pose_background::Backdrop;
use crate::app::pose_backdrop_gpu as stage_backdrop;
use shader_edit::canvas;
use shader_edit::instance::{self, Names, SlotKind};

use crate::app::App;
use crate::app::art_reads::{DiscLook, Got, LookKey, MapKey};
use crate::app::object_picture::{Floor, ObjectPicture, Shot, Stands, Stood};
use crate::app::picture_lacks;
use crate::app::shader::{BACKGROUND, PreviewPasses, ShaderRead};
use crate::app::shader_edit::OpenShader;
use crate::app::shader_users::{self, User};
use crate::ui::kit::graph::{self, Canvas, Dot, End, Hit, Node, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::wire;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// The tag as nodes, where they lie, and what each curve moves in words.
struct Nodes {
    view: instance::View,
    places: Vec<[f32; 2]>,
    moves: Vec<String>,
}

impl Nodes {
    fn of(shader: &instance::ShaderTag) -> Got<Self> {
        let view = shader.view(0).map_err(|e| e.to_string())?;
        let moves = (0..shader.curves()).map(|n| moved(&view, n)).collect();
        let sizes: Vec<_> = cards(&view).map(|card| graph::rect(&card).size).collect();
        let index = |id: &instance::NodeId| view.nodes.iter().position(|n| n.id == *id);
        let wires: Vec<_> = view.wires.iter().filter_map(|w| Some((index(&w.from)?, index(&w.to)?))).collect();
        let places = canvas::columns(&sizes, &wires);
        Ok(Self { places, moves, view })
    }
}

/// What curve `n` moves: `Base map: moves it across`.
fn moved(view: &instance::View, n: usize) -> String {
    let id = instance::NodeId::Curve(n);
    let to = view.wires.iter().find(|w| w.from == id).and_then(|w| Some((view.node(&w.to)?, &w.into)));
    to.map_or_else(|| format!("Curve {n}"), |(node, into)| format!("{}: {into}", node.title))
}

/// How the preview is looked at.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub on: Shape,
    /// In texels.
    pub size: [u32; 2],
    /// Something is dragged: a picture of another size waits.
    pub moving: bool,
    /// The manually moved camera, if there is one.
    pub held: Option<Camera>,
    pub seconds: f64,
}

/// Where the object it stands on is.
#[derive(Default)]
enum On {
    /// It stands on none.
    #[default]
    None,
    Reading,
    Whole {
        fresh: bool,
    },
    /// The game's renderer does not draw it, and why: its parts that have
    /// the material are drawn alone.
    Parts(String),
}

/// The picture on the device, and what is drawn in it.
struct Face {
    surface: MaterialSurface,
    size: [u32; 2],
    lit: bool,
    drawn: Option<Camera>,
    grid: Option<wgpu::Texture>,
}

#[derive(Default)]
pub(in crate::ui) struct Disc {
    pub(super) camera: Option<(Camera, crate::app::model_view::framing::Bounds)>,
    /// The 3D views show no light (`App::lit`).
    pub flat: bool,
    of: Option<(TagId, MapKey)>,
    rev: Option<u64>,
    /// The tag as a document, or why it does not open.
    pub doc: Option<Got<OpenShader>>,
    /// What each of its slots is for.
    pub names: Names,
    nodes: Option<Got<Nodes>>,
    pub view: View,
    asked: Option<LookKey>,
    held: Option<LookKey>,
    /// What the compiled part of the tag says.
    pub read: Option<Got<ShaderRead>>,
    look: Option<Got<MaterialPreview>>,
    /// What of the material the look leaves out, a sentence each.
    left: Vec<String>,
    /// No pass of it draws on a shape: a particle's or a decal's.
    blank: bool,
    /// The look that shows is not of the tag as it is now.
    waiting: bool,
    /// The object it stands on, all of it.
    on: On,
    whole: ObjectPicture,
    whole_left: Vec<String>,
    face: Option<Face>,
    id: Option<ExternalTextureId>,
    graph: Option<(MapKey, Got<shader_users::Graph>)>,
    users: Option<Vec<User>>,
}

impl Disc {
    pub(super) fn is_open(&self, app: &App, tag: TagId) -> bool {
        self.of.as_ref().is_some_and(|(id, map)| *id == tag && *map == app.art_map())
    }

    /// The tag in front is `tag`: lets go what is of another.
    pub(super) fn open(&mut self, app: &App, tag: TagId) {
        let of = (tag, app.art_map());
        if self.of.as_ref() != Some(&of) {
            let graph = self.graph.take().filter(|(map, _)| *map == of.1);
            // The next material is often on the same object.
            let whole = std::mem::take(&mut self.whole);
            *self = Self { graph, whole, id: self.id.take(), of: Some(of), ..Self::default() };
        }
    }

    /// Reads `tag`, the one that is open, as it is now, on `on`.
    pub(super) fn follow(&mut self, app: &mut App, tag: TagId, on: Shape) {
        let rev = app.shown_tags().rev();
        if self.rev != Some(rev) {
            self.rev = Some(rev);
            let doc = app.shader_doc(tag);
            let mut nodes = doc.as_ref().map_err(Clone::clone).and_then(|d| Nodes::of(&d.shader));
            // The same nodes stay where they were put.
            if let (Ok(new), Some(Ok(old))) = (&mut nodes, &self.nodes)
                && new.view.nodes.iter().map(|n| &n.id).eq(old.view.nodes.iter().map(|n| &n.id))
            {
                new.places.clone_from(&old.places);
            }
            self.names = doc.as_ref().map(|d| d.shader.names()).unwrap_or_default();
            (self.doc, self.nodes) = (Some(doc), Some(nodes));
        }
        self.look_at(app, (tag, rev, on, app.light_key()));
    }

    /// Reads the look `want` unless it is the one held.
    fn look_at(&mut self, app: &mut App, want: LookKey) {
        // One is read at a time: while a value is dragged the next look is
        // the newest one, not every one between. Twice, so the next is
        // asked for in the frame the last comes in.
        for _ in 0..2 {
            if self.asked.is_none() && self.held.as_ref() != Some(&want) {
                self.asked = Some(want);
            }
            let Some(key) = self.asked else { break };
            let Some(got) = app.art_look(&key) else { break };
            self.asked = None;
            self.held = Some(key);
            self.take(got);
        }
        self.waiting = self.held.as_ref() != Some(&want);
    }

    fn take(&mut self, got: Got<DiscLook>) {
        let (look, read) = match got {
            Ok(DiscLook { drawn, read }) => (drawn, read),
            Err(why) => (Err(why.clone()), Err(why)),
        };
        let passes = match (&look, &read) {
            (Ok(look), Ok(read)) => Some(PreviewPasses::of(read, &material_draws(look))),
            _ => None,
        };
        self.blank = passes.as_ref().is_some_and(|p| p.drawn == 0);
        self.left = match (&passes, &look) {
            (Some(passes), _) => passes.sentences(),
            (None, Err(why)) => vec![why.clone()],
            _ => Vec::new(),
        };
        self.look = Some(look);
        self.read = Some(read);
        self.face = None;
    }

    /// The objects that have the material, by path.
    pub(super) fn users(&mut self, app: &mut App) -> Vec<(TagId, String)> {
        self.owners(app).iter().map(|u| (u.object, u.name.clone())).collect()
    }

    /// The same, with which of their materials it is.
    pub(super) fn owners(&mut self, app: &mut App) -> &[User] {
        if self.graph.is_none()
            && let Some(graph) = app.art_users()
        {
            self.graph = Some((app.art_map(), graph));
        }
        if self.users.is_none()
            && let (Some((_, Ok(graph))), Some((tag, _))) = (&self.graph, &self.of)
        {
            self.users = Some(shader_users::users_of(*tag, graph));
        }
        self.users.as_deref().unwrap_or_default()
    }

    /// Whether [`Self::users`] has its answer.
    pub(super) fn users_known(&self) -> bool {
        self.users.is_some() || matches!(self.graph, Some((_, Err(_))))
    }

    /// How long what moves by itself in the picture takes to come round: in
    /// the whole object when it stands on one.
    pub(super) fn swing(&self) -> Option<f64> {
        if let On::Whole { .. } = self.on {
            return self.whole.swing();
        }
        let Some(Ok(read)) = &self.read else { return None };
        Some(read.clock_length()).filter(|length| !read.animations.is_empty() && *length > 0.0)
    }

    /// The picture `at` asks for. An object is drawn whole by the game's
    /// renderer; one that has none, by the parts that have the material.
    pub(super) fn paint(&mut self, app: &mut App, gpu: &mut Gpu<'_>, at: &Look) -> Option<TextureId> {
        self.camera = None;
        self.on = match at.on {
            Shape::Object(object) => match self.whole.follow(app, &[object], gpu.ctx) {
                Stands::Reading => On::Reading,
                Stands::Ready { fresh } => On::Whole { fresh },
                Stands::Refused(why) => On::Parts(picture_lacks::plain_why(why).to_owned()),
            },
            _ => On::None,
        };
        match self.on {
            On::Reading => None,
            On::Whole { .. } => match at.on {
                Shape::Object(object) => self.paint_whole(app, gpu, at, object),
                _ => None,
            },
            On::None | On::Parts(_) => self.paint_shape(gpu, at, app.model_view.backdrop),
        }
    }

    fn paint_whole(&mut self, app: &mut App, gpu: &mut Gpu<'_>, at: &Look, object: TagId) -> Option<TextureId> {
        let size = self.whole.size().filter(|_| at.moving).unwrap_or(at.size);
        let bounds = self.whole.bounds()?;
        let camera = camera(at.on, bounds, at.held, size);
        self.camera = Some((camera, bounds));
        let shot = Shot { camera, size, seconds: None, flat: self.flat, background: BACKGROUND, floor: Floor::Under, backdrop: Some(app.model_view.backdrop) };
        let picture = self.whole.draw(app, gpu, shot, &[Stood::alone(object)]);
        self.whole_left = self.whole.lacks().to_vec();
        picture
    }

    fn paint_shape(&mut self, gpu: &mut Gpu<'_>, at: &Look, backdrop: Backdrop) -> Option<TextureId> {
        let Look { size, moving, held, seconds, .. } = *at;
        let Some(Ok(look)) = &mut self.look else { return None };
        let lit = !self.flat;
        if self.face.as_ref().is_none_or(|f| f.lit != lit || f.grid.is_some() != (backdrop == Backdrop::Grid) || f.size != size && !moving) {
            look.lighting = if lit { Lighting::Game } else { Lighting::Flat };
            let surface = MaterialSurface::new(gpu.device, gpu.queue, look, size);
            let grid = (backdrop == Backdrop::Grid).then(|| stage_backdrop::grid_target(gpu.device, surface.color().size(), surface.color().format()));
            let view = grid.as_ref().unwrap_or_else(|| surface.color()).create_view(&Default::default());
            let kept = self.id.filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            self.face = Some(Face { surface, size, lit, drawn: None, grid });
        }
        let face = self.face.as_mut()?;
        let view = camera(look.shape, look.bounds, held, face.size);
        self.camera = Some((view, look.bounds));
        if face.drawn != Some(view) {
            face.drawn = Some(view);
            look.camera = view;
            face.surface.draw(gpu.device, gpu.queue, look, BACKGROUND);
        }
        face.surface.draw_at(gpu.device, gpu.queue, look, BACKGROUND, seconds);
        if let Some(grid) = &face.grid {
            stage_backdrop::composite_grid(gpu.device, gpu.queue, face.surface.color(), face.surface.depth(), &look.camera, Some(look.bounds), BACKGROUND, grid);
        }
        self.id.map(|id| id.texture_id())
    }

    /// Whether the ball stays empty, as nothing of the material draws on it.
    pub(in crate::ui) fn is_blank(&self) -> bool {
        self.blank
    }

    /// The material by itself on a ball, for the hover card of its tag
    /// (docs/apps/studio/frame.md, "Tag hover card"). None while it is read.
    pub(in crate::ui) fn ball(&mut self, app: &mut App, gpu: &mut Gpu<'_>, tag: TagId, size: [u32; 2]) -> Option<Got<TextureId>> {
        self.open(app, tag);
        self.look_at(app, (tag, app.shown_tags().rev(), Shape::Sphere, app.light_key()));
        if let Some(Err(why)) = &self.look {
            return Some(Err(why.clone()));
        }
        let at = Look { on: Shape::Sphere, size, moving: false, held: None, seconds: 0.0 };
        self.paint_shape(gpu, &at, Backdrop::Plain).map(Ok)
    }

    /// Whether the picture is not yet of the tag as it is now.
    pub(super) fn busy(&self) -> bool {
        match self.on {
            On::Reading => true,
            On::Whole { fresh } => !fresh || self.whole.size().is_none(),
            On::None | On::Parts(_) => self.waiting,
        }
    }

    /// What the picture leaves out, each in words.
    fn not_drawn(&self) -> &[String] {
        if matches!(self.on, On::Whole { .. }) { &self.whole_left } else { &self.left }
    }

    /// The line at the foot of the picture.
    pub(super) fn said(&self) -> String {
        let left = match self.not_drawn().len() {
            0 => String::new(),
            1 => "1 thing not drawn".to_owned(),
            n => format!("{n} things not drawn"),
        };
        let on = match (&self.on, &self.look) {
            (On::Whole { fresh: false }, _) => "Reading the changes…",
            (On::Whole { .. }, _) if self.whole.size().is_some() => "",
            (On::Reading | On::Whole { .. }, _) | (_, None) => return "Reading it\u{2026}".to_owned(),
            (_, Some(Err(why))) => return why.clone(),
            (_, Some(Ok(look))) => match &look.coverage {
                Some(c) if !c.isolated() => "It is on no part of this object, so it covers every one",
                Some(_) => "Only the parts that have it",
                None => "",
            },
        };
        [on, left.as_str()].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("   ")
    }

    /// The tag as nodes, to read: each line goes from what gives a value to
    /// what takes it.
    pub(super) fn draw_nodes(&mut self, cx: &mut Cx<'_, '_>, size: [f32; 2], thumbs: &BTreeMap<String, TextureId>) -> Result<(), String> {
        const OFF: &str = "A material from the disc is changed in its Form. Make it a graph to join nodes";
        let Nodes { view, places, .. } = match &self.nodes {
            Some(Ok(nodes)) => nodes,
            Some(Err(why)) => return Err(why.clone()),
            None => return Ok(()),
        };
        let shader = self.doc.as_ref().and_then(|doc| doc.as_ref().ok()).map(|doc| &doc.shader);
        let index = |id: &instance::NodeId| view.nodes.iter().position(|n| n.id == *id);
        let nodes: Vec<_> = cards(view).zip(&view.nodes).zip(places).map(|((mut card, node), &at)| {
            card.at = at;
            if let Some(slot) = bitmap_slot(&node.id) {
                card.picture = Some((|| {
                    let instance::SlotValue::Bitmap { path: Some(path), .. } = shader?.value(slot)? else { return None };
                    thumbs.get(&path).copied()
                })());
            }
            card
        }).collect();
        let wires: Vec<Wire<'_>> = view
            .wires
            .iter()
            .filter_map(|w| {
                let row = view.wires_to(&w.to).position(|other| other == w)?;
                let from = End { node: index(&w.from)? as u32, row: 0, gives: true };
                Some(Wire { from, to: End { node: index(&w.to)? as u32, row, gives: false }, bends: &[], broken: false, words: "" })
            })
            .collect();
        let joins = |_: End, _: End| Err(OFF.to_owned());
        let hits = Canvas { id: "material-disc", nodes: &nodes, wires: &wires, groups: &[], joins: &joins, off: None }.show(cx.ui, size, &mut self.view);
        // They may be put where they read better: that is all that changes.
        for hit in hits {
            if let (Hit::Moved { places, .. }, Some(Ok(nodes))) = (hit, &mut self.nodes) {
                for (n, at) in places {
                    if let Some(place) = nodes.places.get_mut(n as usize) {
                        *place = at;
                    }
                }
            }
        }
        Ok(())
    }

    /// The pictures its slots have, by path.
    pub(super) fn pictures(&self) -> Vec<String> {
        let Some(Ok(doc)) = &self.doc else { return Vec::new() };
        let slots = (0..doc.shader.slots(SlotKind::Bitmap)).map(|n| doc.shader.value(instance::Slot::new(SlotKind::Bitmap, n)));
        slots.filter_map(|v| if let Some(instance::SlotValue::Bitmap { path: Some(path), .. }) = v { Some(path) } else { None }).collect()
    }

    /// What curve `n` moves, in words.
    pub(super) fn moved(&self, n: usize) -> &str {
        match &self.nodes {
            Some(Ok(nodes)) => nodes.moves.get(n).map_or("A curve", String::as_str),
            _ => "A curve",
        }
    }

    /// What of the tag is not known or not drawn, a sentence each.
    pub(super) fn unknown(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(Ok(doc)) = &self.doc {
            out.extend(doc.no_template.clone());
        }
        if let Some(Ok(nodes)) = &self.nodes {
            out.extend(nodes.view.problems.iter().cloned());
        }
        if let Some(Ok(read)) = &self.read {
            out.extend(read.problems.iter().cloned());
        }
        // A look that cannot be read shows nothing and says why itself.
        if let On::Parts(why) = &self.on
            && !matches!(self.look, Some(Err(_)))
        {
            out.push(format!("The preview shows only the parts that have it: {why}"));
        }
        out.extend(self.not_drawn().iter().map(|l| format!("The preview: {l}")));
        out
    }

    /// The single selection's name, description and kind.
    pub(super) fn picked(&self) -> Option<(&instance::NodeId, &str, &'static str)> {
        let Some(Ok(nodes)) = &self.nodes else { return None };
        let mut picked = self.view.picked.iter();
        let one = nodes.view.nodes.get(*picked.next()? as usize)?;
        picked.next().is_none().then_some((&one.id, one.title.as_str(), kind(&one.id).1))
    }
}

pub(super) fn camera(shape: Shape, bounds: crate::app::model_view::framing::Bounds, held: Option<Camera>, size: [u32; 2]) -> Camera {
    held.map_or_else(|| seen(shape, bounds, shape.view().into(), 1.0, size), |camera| crate::app::model_view::framing::clipped(camera, bounds))
}

/// The whole of `shape` turned to `turn` in a picture of `size`, from
/// `near` times nearer.
pub(super) fn seen(shape: Shape, bounds: ([f32; 3], [f32; 3]), turn: [f32; 2], near: f32, size: [u32; 2]) -> Camera {
    use crate::app::model_view::framing;
    let angle = if shape == Shape::Quad && turn == <[f32; 2]>::from(shape.view()) {
        [0.0, 1.55]
    } else {
        turn
    };
    // Fitted as it first stands, so turning it does not bring it nearer.
    let first = if shape == Shape::Quad { angle } else { <[f32; 2]>::from(shape.view()) };
    let mut camera = framing::fit(bounds, &[], first, size, 0.10);
    camera.exact = None;
    [camera.yaw, camera.pitch] = angle;
    let minimum = framing::corners(bounds).into_iter().map(|p| {
        (0..3).map(|i| (camera.target[i] - p[i]) * camera.forward()[i]).sum::<f32>()
    }).fold(0.0, f32::max);
    camera.distance = (camera.distance / near.max(0.05)).max(minimum + camera.distance * 0.025);
    framing::clipped(camera, bounds)
}

/// The same cards measure the graph's layout and draw its contents.
fn cards(view: &instance::View) -> impl Iterator<Item = Node<'_>> {
    view.nodes.iter().enumerate().map(|(n, node)| {
        let takes = view.wires_to(&node.id).map(|w| Dot { name: &w.into, does: &w.into, colour: ink(&w.from), joined: true, ..Dot::default() });
        let gives = Dot { name: &node.detail, does: &node.detail, colour: ink(&node.id), joined: view.wires.iter().any(|w| w.from == node.id), ..Dot::default() };
        let (icon, does) = kind(&node.id);
        Node {
            id: n as u32, at: [0.0; 2], icon, name: &node.title, does,
            picture: bitmap_slot(&node.id).map(|_| None),
            screen: false, middle: false, takes: takes.collect(), gives: vec![gives], wrong: None, off: false,
        }
    })
}

fn bitmap_slot(id: &instance::NodeId) -> Option<instance::Slot> {
    match id {
        instance::NodeId::Slot(slot) if slot.kind == SlotKind::Bitmap => Some(*slot),
        _ => None,
    }
}

fn kind(id: &instance::NodeId) -> (Icon, &'static str) {
    use instance::NodeId as N;
    match id {
        N::Time => (Icon::Clock, "How long the level has run"),
        N::Object(_) => (Icon::Crate, "A value the object gives, as its shield does"),
        N::Curve(_) => (Icon::Curve, "Makes a value from another along a curve"),
        N::Slot(s) => match s.kind {
            SlotKind::Bitmap => (Icon::Picture, "A picture the material reads"),
            SlotKind::Colour => (Icon::Colour, "A colour the material reads"),
            SlotKind::Vector => (Icon::Axes, "Four numbers the material reads"),
        },
        N::Pass { .. } => (Icon::Layers, "One time the material is drawn"),
        N::Shader => (Icon::Material, "What the passes add up to"),
    }
}

/// The colour of what a node gives.
fn ink(id: &instance::NodeId) -> [f32; 4] {
    use instance::NodeId as N;
    match id {
        N::Slot(s) if s.kind == SlotKind::Vector => wire::DIRECTION,
        N::Slot(_) | N::Pass { .. } | N::Shader => wire::COLOUR,
        N::Time | N::Object(_) | N::Curve(_) => wire::NUMBER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_turned_and_gone_nearer_from_where_it_fits() {
        let bounds = ([-1.0; 3], [1.0; 3]);
        let whole = seen(Shape::Sphere, bounds, [0.4, 0.3], 1.0, [200, 300]);
        let near = seen(Shape::Sphere, bounds, [1.0, 0.5], 2.0, [200, 300]);
        assert_eq!((near.yaw, near.pitch, near.distance), (1.0, 0.5, whole.distance / 2.0));
        assert_eq!(near.target, whole.target);
    }

    /// The picture of a whole object has its own list of what is left out,
    /// and says it reads until there is one.
    #[test]
    fn an_object_drawn_whole_says_what_it_leaves_out() {
        let mut disc = Disc { left: vec!["of the look".into()], whole_left: vec!["a".into(), "b".into()], ..Disc::default() };
        disc.on = On::Whole { fresh: true };
        assert_eq!(disc.not_drawn(), ["a", "b"]);
        assert_eq!((disc.said().as_str(), disc.busy()), ("Reading it\u{2026}", true));
        disc.on = On::Parts("it has no tables".into());
        assert_eq!(disc.not_drawn(), ["of the look"]);
        assert!(disc.unknown().iter().any(|l| l.ends_with("it has no tables")));
    }

    #[test]
    fn a_curve_is_called_by_what_it_moves() {
        let node = |id, title: &str| instance::ViewNode { id, title: title.into(), detail: String::new(), fields: Vec::new() };
        let slot = instance::NodeId::Slot(instance::Slot::new(SlotKind::Bitmap, 0));
        let view = instance::View {
            nodes: vec![node(instance::NodeId::Curve(0), "Curve 0"), node(slot.clone(), "Base map")],
            wires: vec![instance::Wire { from: instance::NodeId::Curve(0), to: slot, into: "moves it across".into() }],
            problems: Vec::new(),
        };
        assert_eq!([moved(&view, 0), moved(&view, 1)], ["Base map: moves it across", "Curve 1"]);
    }

    #[test]
    fn a_look_that_cannot_be_read_says_why() {
        let mut disc = Disc::default();
        assert_eq!(disc.said(), "Reading it\u{2026}");
        disc.take(Err("this map has no such shader".into()));
        assert_eq!(disc.said(), "this map has no such shader");
        assert_eq!(disc.left, ["this map has no such shader"]);
        assert_eq!(disc.swing(), None);
    }
}
