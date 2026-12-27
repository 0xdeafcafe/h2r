//! A material of the disc: what its tag says, the look of it the preview
//! draws, and it as nodes to read (docs/apps/studio/design/material.md).
//! The look is read on a worker for each change of the tag; the last one
//! stays until the next is in.

use dear_imgui_rs::TextureId;
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::{Camera, Ortho};
use scenario_edit::native_view::Lighting;
use scenario_edit::native_view::preview::{MaterialPreview, MaterialSurface, Shape, material_draws};
use shader_edit::canvas::Rect;
use shader_edit::instance::{self, Names, SlotKind};

use crate::app::App;
use crate::app::art_reads::{DiscLook, Got, LookKey, MapKey};
use crate::app::shader::{BACKGROUND, PreviewPasses, ShaderRead};
use crate::app::shader_edit::OpenShader;
use crate::app::shader_users::{self, User};
use crate::ui::kit::graph::{Canvas, Dot, End, Hit, Node, View, Wire};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::wire;
use crate::ui::shell::Cx;
use crate::viewport::Gpu;

/// The tag as nodes, where they lie, and what each curve moves in words.
struct Nodes {
    view: instance::View,
    places: Vec<Rect>,
    moves: Vec<String>,
}

impl Nodes {
    fn of(shader: &instance::ShaderTag) -> Got<Self> {
        let view = shader.view(0).map_err(|e| e.to_string())?;
        let moves = (0..shader.curves()).map(|n| moved(&view, n)).collect();
        Ok(Self { places: view.places(), moves, view })
    }
}

/// What curve `n` moves: `Base map: moves it across`.
fn moved(view: &instance::View, n: usize) -> String {
    let id = instance::NodeId::Curve(n);
    let to = view.wires.iter().find(|w| w.from == id).and_then(|w| Some((view.node(&w.to)?, &w.into)));
    to.map_or_else(|| format!("Curve {n}"), |(node, into)| format!("{}: {into}", node.title))
}

/// The picture on the device, and what is drawn in it.
struct Face {
    surface: MaterialSurface,
    size: [u32; 2],
    lit: bool,
    drawn: Option<([f32; 2], f32)>,
}

#[derive(Default)]
pub(super) struct Disc {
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
    base: Option<Camera>,
    /// What of the material the preview leaves out, a sentence each.
    pub left: Vec<String>,
    /// The look that shows is not of the tag as it is now.
    pub waiting: bool,
    face: Option<Face>,
    id: Option<ExternalTextureId>,
    graph: Option<(MapKey, Got<shader_users::Graph>)>,
    users: Option<Vec<User>>,
}

impl Disc {
    /// The tag in front is `tag`, shown on `on`.
    pub(super) fn follow(&mut self, app: &mut App, tag: TagId, on: Shape) {
        let of = (tag, app.art_map());
        if self.of.as_ref() != Some(&of) {
            let graph = self.graph.take().filter(|(map, _)| *map == of.1);
            *self = Self { graph, id: self.id.take(), of: Some(of), ..Self::default() };
        }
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
        let want = (tag, rev, on);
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
        self.left = match (&look, &read) {
            (Ok(look), Ok(read)) => PreviewPasses::of(read, &material_draws(look)).sentences(),
            (Err(why), _) => vec![why.clone()],
            _ => Vec::new(),
        };
        self.base = look.as_ref().ok().map(|l| l.camera);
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

    /// Whether something in it moves with time.
    pub(super) fn plays(&self) -> bool {
        matches!(&self.read, Some(Ok(read)) if !read.animations.is_empty() && read.clock_length() > 0.0)
    }

    /// The picture, `size` in texels, turned to `turn` from `near` times
    /// nearer than usual, `seconds` in. One of another size is made when
    /// nothing is `moving`.
    pub(super) fn paint(&mut self, gpu: &mut Gpu<'_>, size: [u32; 2], moving: bool, turn: [f32; 2], near: f32, seconds: f64) -> Option<TextureId> {
        let (Some(Ok(look)), Some(base)) = (&mut self.look, &self.base) else { return None };
        let lit = !self.flat;
        if self.face.as_ref().is_none_or(|f| f.lit != lit || f.size != size && !moving) {
            look.lighting = if lit { Lighting::Game } else { Lighting::Flat };
            let surface = MaterialSurface::new(gpu.device, gpu.queue, look, size);
            let view = surface.color().create_view(&Default::default());
            let kept = self.id.filter(|id| gpu.renderer.update_external_texture(*id, &view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&view).ok());
            self.face = Some(Face { surface, size, lit, drawn: None });
        }
        let face = self.face.as_mut()?;
        if face.drawn != Some((turn, near)) {
            face.drawn = Some((turn, near));
            look.camera = turned(base, turn, near);
            face.surface.draw(gpu.device, gpu.queue, look, BACKGROUND);
        }
        face.surface.draw_at(gpu.device, gpu.queue, look, BACKGROUND, seconds);
        self.id.map(|id| id.texture_id())
    }

    /// The line at the foot of the picture.
    pub(super) fn said(&self) -> String {
        match &self.look {
            None => "Reading it\u{2026}".to_owned(),
            Some(Err(why)) => why.clone(),
            Some(Ok(look)) => {
                let on = match &look.coverage {
                    Some(c) if !c.isolated() => "It is on no part of this object, so it covers every one",
                    Some(_) => "The parts that have it",
                    None => "",
                };
                let left = match self.left.len() {
                    0 => String::new(),
                    1 => "1 thing not drawn".to_owned(),
                    n => format!("{n} things not drawn"),
                };
                [on, left.as_str()].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join("   ")
            }
        }
    }

    /// The tag as nodes, to read: each line goes from what gives a value to
    /// what takes it.
    pub(super) fn draw_nodes(&mut self, cx: &mut Cx<'_, '_>, size: [f32; 2]) -> Result<(), String> {
        const OFF: &str = "A material from the disc is changed in its Form. Make it a graph to join nodes";
        let Nodes { view, places, .. } = match &self.nodes {
            Some(Ok(nodes)) => nodes,
            Some(Err(why)) => return Err(why.clone()),
            None => return Ok(()),
        };
        let index = |id: &instance::NodeId| view.nodes.iter().position(|n| n.id == *id);
        let nodes: Vec<Node<'_>> = view
            .nodes
            .iter()
            .zip(places)
            .enumerate()
            .map(|(n, (node, place))| {
                let takes = view.wires_to(&node.id).map(|w| Dot { name: &w.into, does: &w.into, colour: ink(&w.from), joined: true, ..Dot::default() });
                let gives = Dot { name: &node.detail, does: &node.detail, colour: ink(&node.id), joined: view.wires.iter().any(|w| w.from == node.id), ..Dot::default() };
                let (icon, does) = kind(&node.id);
                Node { id: n as u32, at: place.at, icon, name: &node.title, does, picture: None, takes: takes.collect(), gives: vec![gives], wrong: None, off: false }
            })
            .collect();
        let wires: Vec<Wire<'_>> = view
            .wires
            .iter()
            .filter_map(|w| {
                let row = view.wires_to(&w.to).position(|other| other == w)?;
                let from = End { node: index(&w.from)? as u32, row: 0, gives: true };
                Some(Wire { from, to: End { node: index(&w.to)? as u32, row, gives: false }, bends: &[] })
            })
            .collect();
        let joins = |_: End, _: End| Err(OFF.to_owned());
        let hits = Canvas { id: "material-disc", nodes: &nodes, wires: &wires, groups: &[], joins: &joins, off: None }.show(cx.ui, size, &mut self.view);
        // They may be put where they read better: that is all that changes.
        for hit in hits {
            if let (Hit::Moved { places, .. }, Some(Ok(nodes))) = (hit, &mut self.nodes) {
                for (n, at) in places {
                    if let Some(place) = nodes.places.get_mut(n as usize) {
                        place.at = at;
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
        out.extend(self.left.iter().map(|l| format!("The preview: {l}")));
        out
    }

    /// The node picked among them, when it is one.
    pub(super) fn picked(&self) -> Option<&instance::NodeId> {
        let Some(Ok(nodes)) = &self.nodes else { return None };
        let mut picked = self.view.picked.iter();
        let one = nodes.view.nodes.get(*picked.next()? as usize)?;
        picked.next().is_none().then_some(&one.id)
    }
}

/// `base` turned to `[yaw, pitch]` and `near` times nearer.
fn turned(base: &Camera, [yaw, pitch]: [f32; 2], near: f32) -> Camera {
    let near = near.max(0.05);
    let ortho = base.ortho.map(|o| Ortho { span: o.span / near, ..o });
    Camera { yaw, pitch, distance: base.distance / near, exact: None, ortho, ..*base }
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
    use scenario_edit::native_view::preview;

    #[test]
    fn it_is_turned_and_gone_nearer_from_where_it_was_framed() {
        let base = preview::framing(([-1.0; 3], [1.0; 3]), 0.4, 0.3);
        let near = turned(&base, [1.0, 0.5], 2.0);
        assert_eq!((near.yaw, near.pitch, near.distance), (1.0, 0.5, base.distance / 2.0));
        assert_eq!(near.target, base.target);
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
        assert!(!disc.plays());
    }
}
