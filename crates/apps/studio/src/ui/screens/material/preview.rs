//! The Preview pane (docs/apps/studio/design/material.md, "Preview"): the
//! material on a ball, a sheet or an object of the level, turned and gone
//! nearer. A graph of our own is drawn by Studio (`app::graph_picture`), a
//! material of the disc by the game's own passes, on the first object that
//! has it, all of which the game's renderer draws (`app::object_picture`). It
//! draws again only when something it shows is another one, and while it
//! plays.

use std::collections::BTreeMap;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use scenario_edit::geometry::{Camera, Ortho};
use scenario_edit::native_view::preview::{self, Shape as OnShape};
use shader_edit::graph::{End, Graph, Kind, NodeId, ObjectBlock, Op, Program, Template};

use super::disc::{self, Disc};
use super::sheet::Sheet;
use super::words;
use crate::app::{Action, App};
use crate::app::material::MaterialAction;
use crate::app::model_view::{Orbit, framing};
use crate::app::pose_background::Backdrop;
use crate::app::art_reads::{Got, MapKey};
use crate::app::graph_picture::{BACKGROUND, Mesh, Painter, Shape, Shown, Target};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::{Stage, StageHit};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::still;
use crate::ui::picture_actions;
use crate::ui::screens::lit_by;
use crate::ui::screens::parts::{objects, texels};
use crate::ui::shell::Cx;
use crate::ui::tags::restart::OrbitRecord;
use crate::viewport::Gpu;

/// The most objects that have the material in the list of what it goes on.
const USERS: usize = 12;
/// How much of the picture what is on it fills.
pub(super) const FILL: f32 = 0.86;
const SUBJECT_W: f32 = size::MATERIAL_TOOLS[0];
const RETAIL_LIGHT_W: f32 = size::MATERIAL_TOOLS[1];
pub(super) const LIGHT_W: f32 = size::MATERIAL_TOOLS[2];
pub(super) const INLINE_TOOLS: f32 = size::TOOL + LIGHT_W;
/// A small picture's texels: a node's well, and a card's.
pub(super) const SMALL: [u32; 2] = [280, 128];
const CARD: [u32; 2] = [264, 156];

/// What lights it. The retail look is the disc material's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Light {
    #[default]
    Room,
    Sun,
    Night,
}

impl Light {
    const ALL: [Self; 3] = [Self::Room, Self::Sun, Self::Night];
    const WORDS: [&'static str; 3] = ["Room", "Sun", "Night"];

    fn block(self) -> ObjectBlock {
        let room = ObjectBlock::default();
        match self {
            Self::Room => room,
            Self::Sun => ObjectBlock { light: [[0.22, 0.26, 0.34], [0.0; 3], [0.0; 3], [0.1, 0.12, 0.16]], key_colour: [1.5, 1.4, 1.2], ..room },
            Self::Night => ObjectBlock { light: [[0.05, 0.06, 0.09], [0.0; 3], [0.0; 3], [0.02, 0.03, 0.05]], key_colour: [0.2, 0.25, 0.38], ..room },
        }
    }
}

/// A picture on the device that the window shows.
#[derive(Default)]
struct Face {
    target: Option<Target>,
    id: Option<ExternalTextureId>,
}

impl Face {
    /// Its target, `size` in texels.
    fn fit(&mut self, gpu: &mut Gpu<'_>, size: [u32; 2]) -> Option<&Target> {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let target = Target::new(gpu.device, size);
            let kept = self.id.filter(|id| gpu.renderer.update_external_texture(*id, &target.view).is_ok());
            self.id = kept.or_else(|| gpu.renderer.register_external_texture(&target.view).ok());
            self.target = Some(target);
        }
        self.target.as_ref()
    }

    fn texture(&self) -> Option<TextureId> {
        self.id.map(|id| id.texture_id())
    }

    fn free(self, gpu: &mut Gpu<'_>) {
        if let Some(id) = self.id {
            gpu.retire(id);
        }
    }
}

/// Everything the picture is made of: it is drawn again when any is not
/// what it was.
#[derive(Clone, PartialEq)]
struct Look {
    program: Option<Arc<Program>>,
    values: Vec<[f32; 4]>,
    part: Option<u16>,
    camera: Camera,
    grid: bool,
    light: Light,
    lit: bool,
    seconds: f32,
    hurt: [f32; 2],
    size: [u32; 2],
    /// Counts the shapes and the pictures that came in.
    came: u64,
}

pub(super) struct Preview {
    painter: Option<Painter>,
    of: Option<(MapKey, u64)>,
    pub on: OnShape,
    /// The disc material it is on for. `chosen` once what it stands on is
    /// settled, and `by_itself` when no one picked that.
    whose: Option<(MapKey, TagId)>,
    chosen: bool,
    by_itself: bool,
    /// The one material of the object a graph goes on; every one without.
    part: Option<u16>,
    stand: Option<(OnShape, Got<(Shape, Mesh)>)>,
    orbit: Orbit,
    light: Light,
    lit: bool,
    beside_ball: bool,
    graph_backdrop: Backdrop,
    pub playing: bool,
    pub(super) seconds: f32,
    hurt: [f32; 2],
    came: u64,
    face: Face,
    drawn: Option<Look>,
    /// A frame was drawn that says the next one builds.
    said: bool,
    /// The pictures of the nodes, by path, and whether each is of the
    /// picture as it is now.
    small: BTreeMap<String, (Face, bool)>,
    cards: [Face; Template::ALL.len()],
    typed: String,
}

impl Preview {
    pub(super) fn new() -> Self {
        Self {
            painter: None,
            of: None,
            on: OnShape::Sphere,
            whose: None,
            chosen: false,
            by_itself: false,
            part: None,
            stand: None,
            orbit: Orbit::default(),
            light: Light::Room,
            lit: true,
            beside_ball: false,
            graph_backdrop: Backdrop::Plain,
            playing: false,
            seconds: 0.0,
            hurt: [1.0; 2],
            came: 0,
            face: Face::default(),
            drawn: None,
            said: false,
            small: BTreeMap::new(),
            cards: Default::default(),
            typed: String::new(),
        }
    }

    /// Lets go what is of another map, or of tags as they were.
    pub(super) fn follow(&mut self, app: &App) {
        let now = (app.art_map(), app.shown_tags().rev());
        if self.of.as_ref() == Some(&now) {
            return;
        }
        if self.of.as_ref().is_some_and(|(map, _)| *map != now.0) && matches!(self.on, OnShape::Object(_)) {
            self.stand_on(OnShape::Sphere);
        }
        self.of = Some(now);
        self.came += 1;
        if let Some(p) = &mut self.painter {
            p.forget_pictures();
        }
        for (_, fresh) in self.small.values_mut() {
            *fresh = false;
        }
    }

    pub(super) fn stand_on(&mut self, on: OnShape) {
        if self.on != on {
            (self.on, self.part, self.stand, self.orbit) = (on, None, None, Orbit::default());
        }
    }

    /// Stands the disc material `tag` on the first object that has it, one
    /// of the open level if there is one, once that is known. It stays on
    /// one that has this material too, and on what was picked for it.
    pub(super) fn settle(&mut self, app: &mut App, disc: &mut Disc, tag: TagId) {
        let whose = (app.art_map(), tag);
        if self.whose.as_ref() != Some(&whose) {
            (self.whose, self.chosen) = (Some(whose), false);
        }
        if self.chosen {
            return;
        }
        let users = disc.users(app);
        if !disc.users_known() {
            return;
        }
        (self.chosen, self.by_itself) = (true, true);
        let stays = matches!(self.on, OnShape::Object(id) if users.iter().any(|(user, _)| *user == id));
        if !stays {
            self.stand_on(users.first().map_or(OnShape::Sphere, |(object, _)| OnShape::Object(*object)));
        }
    }

    /// A graph of our own is in front: it goes on a ball, or on what was
    /// picked, not on what a disc material was put on.
    pub(super) fn settle_ours(&mut self) {
        self.whose = None;
        if std::mem::take(&mut self.by_itself) {
            self.stand_on(OnShape::Sphere);
        }
    }

    /// The pictures of `graph`'s nodes that are ready, by node.
    pub(super) fn small(&mut self, app: &mut App, gpu: &mut Gpu<'_>, graph: &Graph) -> BTreeMap<NodeId, TextureId> {
        let paths: Vec<(NodeId, &str)> = graph.nodes.iter().filter_map(|n| Some((n.id, n.kind.picture().filter(|p| !p.is_empty())?))).collect();
        let ready = self.pictures(app, gpu, &paths.iter().map(|(_, p)| *p).collect::<Vec<_>>());
        paths.into_iter().filter_map(|(node, p)| Some((node, *ready.get(p)?))).collect()
    }

    /// The pictures at `paths` that are ready, small. One is made a frame.
    pub(super) fn pictures(&mut self, app: &mut App, gpu: &mut Gpu<'_>, paths: &[&str]) -> BTreeMap<String, TextureId> {
        let mut out = BTreeMap::new();
        let mut made = false;
        let gone: Vec<String> = self.small.keys().filter(|k| !paths.contains(&k.as_str())).cloned().collect();
        for (face, _) in gone.into_iter().filter_map(|k| self.small.remove(&k)) {
            face.free(gpu);
        }
        for path in paths {
            if !made && !self.small.get(*path).is_some_and(|(_, fresh)| *fresh) {
                made = self.make_small(app, gpu, path);
            }
            if let Some(id) = self.small.get(*path).and_then(|(face, _)| face.texture()) {
                out.insert((*path).to_owned(), id);
            }
        }
        out
    }

    /// Draws the picture at `path` small. Whether it was in, and drawn.
    fn make_small(&mut self, app: &mut App, gpu: &mut Gpu<'_>, path: &str) -> bool {
        let Some((program, values)) = alone(path) else { return false };
        let painter = self.painter.get_or_insert_with(|| Painter::new(gpu.device, gpu.queue));
        if !fetch(painter, app, &program, &mut self.came) {
            return false;
        }
        let (mut face, _) = self.small.remove(path).unwrap_or_default();
        // One that did not decode has no picture: its node says so.
        if painter.lacks(&program).is_empty()
            && let Some(target) = face.fit(gpu, SMALL)
        {
            let shape = painter.shape(&Mesh::sheet());
            let shown = Shown { program: &program, values: &values, on: None };
            painter.draw(target, &shape, Some(shown), &square_on(&shape), &ObjectBlock::default(), BACKGROUND);
        }
        self.small.insert(path.to_owned(), (face, true));
        crate::perf::keep_drawing("node pictures");
        true
    }

    /// The pictures of the starts, on a ball. One is made a frame.
    pub(super) fn cards(&mut self, gpu: &mut Gpu<'_>) -> [Option<TextureId>; Template::ALL.len()] {
        if let Some(n) = self.cards.iter().position(|c| c.target.is_none()) {
            let graph = Template::ALL[n].graph();
            let painter = self.painter.get_or_insert_with(|| Painter::new(gpu.device, gpu.queue));
            if let Some(target) = self.cards[n].fit(gpu, CARD)
                && let Ok(program) = graph.compile()
            {
                let shape = painter.shape(&Mesh::ball());
                let (yaw, pitch) = OnShape::Sphere.view();
                let camera = preview::framing_whole(OnShape::Sphere, shape.bounds, [yaw, pitch], CARD, FILL);
                let block = ObjectBlock { shield: 0.6, seconds: 0.4, ..Light::Room.block() };
                let shown = Shown { program: &program, values: &graph.values(), on: None };
                painter.draw(target, &shape, Some(shown), &camera, &block, BACKGROUND);
            }
            crate::perf::keep_drawing("material starts");
        }
        std::array::from_fn(|n| self.cards[n].texture())
    }

    /// The shape it stands on, once it is read.
    fn stand(&mut self, app: &mut App, gpu: &Gpu<'_>) {
        if self.stand.as_ref().is_some_and(|(on, _)| *on == self.on) {
            return;
        }
        let mesh = match self.on {
            OnShape::Sphere => Some(Ok(Mesh::ball())),
            OnShape::Quad => Some(Ok(Mesh::sheet())),
            OnShape::Object(object) => app.art_mesh(object),
        };
        if let Some(mesh) = mesh {
            let painter = self.painter.get_or_insert_with(|| Painter::new(gpu.device, gpu.queue));
            self.stand = Some((self.on, mesh.map(|m| (painter.shape(&m), m))));
            self.came += 1;
        }
    }

    /// The pane for a graph of our own.
    pub(super) fn graph(&mut self, cx: &mut Cx<'_, '_>, id: u64, sheet: &Sheet, name: &str, ball: &mut Preview, above: bool) {
        let ui = cx.ui;
        self.stand(cx.app, cx.gpu);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if !above {
            dock.top(size::PANE_TOOLS, |bar| self.head(cx, bar.width(), &[], true, None));
        }
        dock.fill(|area| {
            if self.on == OnShape::Sphere || (!above && !self.beside_ball) {
                self.subject(cx, sheet, if above { "Ball" } else { name }, area, Some(id), above);
                return;
            }
            let split = if above {
                Len::Part { share: 0.4, least: 0.0, most: size::MATERIAL_BALL }
            } else {
                Len::REST
            };
            let mut columns = area.columns(&[split, Len::REST], size::PANE_GAP).into_iter();
            let left = columns.next().unwrap();
            let right = columns.next().unwrap();
            ball.follow(cx.app);
            ball.stand(cx.app, cx.gpu);
            ball.seconds = self.seconds;
            ball.light = self.light;
            ball.lit = self.lit;
            ball.graph_backdrop = self.graph_backdrop;
            ball.hurt = self.hurt;
            left.draw(ui, |left| {
                still(ui, "##material-ball-view", left.size(), || {
                    ball.subject(cx, sheet, "Ball", Area::here(ui, left.size()), None, above);
                });
            });
            let subject = match self.on {
                OnShape::Sphere => "Ball",
                OnShape::Quad => "Flat sheet",
                OnShape::Object(id) => cx.app.shown_tags().tag(id).map_or("Object", |t| words::leaf(&t.name)),
            }.to_owned();
            right.draw(ui, |right| {
                still(ui, "##material-model-view", right.size(), || {
                    self.subject(cx, sheet, if above { &subject } else { name }, Area::here(ui, right.size()), Some(id), above);
                });
            });
        });
    }

    fn subject(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet, name: &str, area: Area, graph: Option<u64>, above: bool) {
        let stage = if graph.is_some() { "material-stage" } else { "material-ball" };
        let ui = cx.ui;
        let room = area.size();
        let mut words = String::new();
        let mut busy = false;
        let size = texels(ui, room);
        let built = &sheet.built;
        let ready = match (&built.program, &self.stand) {
            (Some(program), Some((_, Ok(_)))) => {
                let painter = self.painter.get_or_insert_with(|| Painter::new(cx.gpu.device, cx.gpu.queue));
                busy |= !fetch(painter, cx.app, program, &mut self.came);
                // A new program takes a moment to build: a frame says so
                // over the last picture first.
                let wait = !painter.is_ready(program) && !std::mem::replace(&mut self.said, true);
                if wait {
                    crate::perf::keep_drawing("material builds");
                }
                busy |= wait;
                !wait
            }
            (_, Some((_, Err(why)))) => {
                words.clone_from(why);
                false
            }
            (None, _) => {
                words.push_str("Put the errors right to see it");
                false
            }
            _ => {
                busy = true;
                false
            }
        };
        if ready {
            self.said = false;
            self.paint(cx.gpu, &built.program, &built.values, size, self.graph_backdrop);
        }
        let seen = matches!(&self.stand, Some((on, Ok(_))) if *on == self.on) && built.program.is_some() && self.drawn.is_some();
        if !seen && busy {
            words = "Reading it…".to_owned();
        }
        let tip = Tip::new("Preview", "Drag to orbit, scroll towards the pointer, or press F to frame. Click a part to put the material there alone");
        let picture = self.face.texture().filter(|_| seen);
        let hit = Stage { id: stage, tip, picture, icon: Icon::Material, words: words.trim_end(), busy }.show(ui, room);
        if picture.is_some() {
            let part = match (&self.stand, self.part) {
                (Some((_, Ok((_, mesh)))), None) if !above && mesh.parts.len() > 1 => format!("On {} parts", mesh.parts.len()),
                (Some((_, Ok((_, mesh)))), Some(m)) => part_words(mesh, m),
                _ => String::new(),
            };
            let old = built.last_good().map(|since| words::ago(ui.time() - since));
            let subject = if above && !part.is_empty() { format!("{name}  /  {part}") } else { name.to_owned() };
            let mut label = vec![(subject.as_str(), t::TEXT)];
            if let Some(age) = &old {
                label.push((age.as_str(), t::GOLD));
            } else if !above && !part.is_empty() {
                label.push((part.as_str(), t::DIM));
            }
            super::glass_note(ui, area, Stick::BottomLeft, &format!("{stage}-label"), None, &label);
        }
        if let Some(_menu) = menu::context(ui, &format!("{stage}-options"), &hit.touch) {
            if MenuRow::new("fit", "Fit").does("Frame this preview alone").show(ui) { self.orbit = Orbit::default(); }
            if let Some(id) = graph {
                if MenuRow::new("parts", "Show all parts").does("Apply the material across the model").show(ui) { self.part = None; }
                menu::sub(ui, "change-model", "Change model", "Choose another preview subject", None, || {
                    if let Some(on) = self.places(ui, cx.app, &[]) {
                        self.stand_on(on);
                    }
                });
                if !above && self.on != OnShape::Sphere
                    && MenuRow::new("material-ball-beside", "Ball beside the subject")
                        .does("Compare with the same material on a ball").check(self.beside_ball).show(ui)
                {
                    self.beside_ball = !self.beside_ball;
                }
                menu::sub(ui, "material-draw-cost", "Drawing cost", "What it takes to draw and update the material", None, || {
                    let (passes, does) = if sheet.graph.glows() { ("2 passes", "Surface and glow") } else { ("1 pass", "Surface") };
                    Row::new("material-passes", passes).icon(Icon::Layers).note(does).says(ui);
                    Row::new("material-value-cost", "Change a value").icon(Icon::Curve)
                        .note("Update values only").does(sheet.built.change.unwrap_or("The program stays the same when only the values change")).says(ui);
                    Row::new("material-wire-cost", "Change a wire").icon(Icon::Link)
                        .note("Compile again").does("A different program is compiled when the graph changes").says(ui);
                });
                self.settings(cx, true, words::hurts(&sheet.graph), None);
                let target = picture_actions::material(format!("graph:{id}"));
                picture_actions::tool(ui, "material-graph-maker", size::TOOL, &target, cx.actions);
                Button::new("apply-graph", "Apply in game", "Replace the target material in the game")
                    .off(Some("The game cannot load a material graph yet")).show(ui);
            }
        }
        if let Some(at) = hit.at && graph.is_some() {
            self.pick_part(at, size);
        }
        let bounds = self.stand.as_ref().and_then(|(_, s)| s.as_ref().ok()).map(|(shape, _)| shape.bounds);
        let seen = self.drawn.as_ref().and_then(|look| bounds.map(|b| (look.camera, b)));
        self.look(ui, &hit, room, seen);
        if picture.is_some() && self.on != OnShape::Sphere {
            let fit = area.inset(Stick::BottomRight, [size::CHIP; 2], Pad::all(space::EDGE));
            if fit.size() == [size::CHIP; 2] {
                fit.overlay(ui, |slot| {
                    bar::plate(ui, slot.size());
                    if Tool::new("material-stage-fit", Icon::Fit, "Fit", "Frame this preview alone").key(Bound::Own("F")).show(ui) {
                        crate::ui::kit::touch::acted("fit");
                        self.orbit = Orbit::default();
                    }
                });
            }
        }
        if self.playing {
            crate::perf::keep_animating("material plays");
        }
    }

    /// The pane for a material of the disc. What moves in it goes by the
    /// clock of every object's picture (`app::object_clock`).
    pub(super) fn disc(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, disc: &mut Disc, dependencies: &mut bool) {
        let ui = cx.ui;
        disc.flat = !cx.app.lit();
        let users = disc.users(cx.app);
        let swing = disc.swing();
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |bar| self.head(cx, bar.width(), &users, false, swing));
        dock.fill(|area| self.disc_stage(cx, tag, disc, area, swing, dependencies));
    }

    fn disc_stage(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, disc: &mut Disc, area: Area, swing: Option<f64>, dependencies: &mut bool) {
        let ui = cx.ui;
        let room = area.size();
        let size = texels(ui, room);
        let moving = ui.is_mouse_down(MouseButton::Left);
        // Until it is known what it is on, a ball would only flash by.
        let look = disc::Look { on: self.on, size, moving, held: self.orbit.held, seconds: cx.app.object_clock.now() };
        let mut picture = if self.chosen { disc.paint(cx.app, cx.gpu, &look) } else { None };
        let mut words = if self.chosen { disc.said() } else { "Finding what has it\u{2026}".to_owned() };
        let busy = !self.chosen || disc.busy();
        if self.chosen && picture.is_none() && busy {
            picture = self.rough(cx.app, cx.gpu, size);
            if picture.is_some() {
                "A first look. The game's own is on its way".clone_into(&mut words);
            }
        }
        if cx.app.model_view.backdrop == Backdrop::Level && !matches!(self.on, OnShape::Object(_)) {
            words = "Level backdrop requires a disc object".to_owned();
        }
        let tip = Tip::new("Preview", "Drag to orbit, scroll towards the pointer, or press F to frame");
        let hit = Stage { id: "material-stage", tip, picture, icon: Icon::Material, words: if picture.is_some() { "" } else { &words }, busy }.show(ui, room);
        if picture.is_some() && let Some(entry) = cx.app.shown_tags().tag(tag) {
            let mut label = vec![(words::leaf(&entry.name), t::TEXT)];
            if !words.is_empty() {
                label.push((words.as_str(), t::DIM));
            }
            super::glass_note(ui, area, Stick::BottomLeft, "material-stage-label", None, &label);
        }
        if let Some(_menu) = menu::context(ui, "material-stage-options", &hit.touch) {
            if MenuRow::new("fit", "Fit").does("Frame this preview alone").show(ui) { self.orbit = Orbit::default(); }
            self.settings(cx, false, false, swing);
            menu::rule(ui);
            let why = disc.doc.as_ref().and_then(|doc| doc.as_ref().err()).map(String::as_str);
            if MenuRow::new("material-dependencies", "Show dependencies").check(*dependencies)
                .does("Read the passes and slots used by the disc material").off(why).show(ui)
            {
                *dependencies = !*dependencies;
            }
            if MenuRow::from_label("Make it a graph###material-make-graph").icon(Icon::Graph)
                .does("Builds the nodes that match it, as a new material of your own").off(why).show(ui)
            {
                cx.actions.push(Action::Material(MaterialAction::MakeGraph(tag)));
            }
            if MenuRow::from_label("Fields###material-view-2").does("Every field of the tag, by its name").show(ui) {
                super::tag::show(cx.app, "data");
            }
            if MenuRow::from_label("Bytes###material-view-3").does("The bytes the game reads").show(ui) {
                super::tag::show(cx.app, "bytes");
            }
            if let Some(entry) = cx.app.shown_tags().tag(tag) {
                let target = picture_actions::material(format!("shad:{}", entry.name));
                picture_actions::tool(ui, "material-tag-maker", size::TOOL, &target, cx.actions);
            }
        }
        self.look(ui, &hit, room, disc.camera);
        if swing.is_some() && cx.app.object_clock.runs() {
            crate::perf::keep_animating("material plays");
        }
    }

    /// The object it stands on, each part in its own base map: a read of
    /// the model and nothing else, so it is there long before the game's own
    /// picture is. None on a shape, or before that is read.
    fn rough(&mut self, app: &mut App, gpu: &mut Gpu<'_>, size: [u32; 2]) -> Option<TextureId> {
        if !matches!(self.on, OnShape::Object(_)) {
            return None;
        }
        self.stand(app, gpu);
        if !matches!(&self.stand, Some((on, Ok(_))) if *on == self.on) {
            return None;
        }
        self.paint(gpu, &None, &[], size, app.model_view.backdrop);
        self.drawn.as_ref().and_then(|_| self.face.texture())
    }

    /// What is asked of the stage.
    fn look(&mut self, ui: &Ui, hit: &StageHit, room: [f32; 2], seen: Option<(Camera, framing::Bounds)>) {
        if hit.picked || hit.touch.key(ui, Key::F) {
            self.orbit = Orbit::default();
        } else if let Some((camera, bounds)) = seen {
            crate::fields::model_view::turn(&mut self.orbit, camera, bounds, room, hit, hit.turn, ui);
        }
    }

    /// Stops or plays the graph's own clock.
    pub(super) fn play_tool(&mut self, ui: &Ui) {
        if Self::plays(ui, self.playing, None) {
            self.playing = !self.playing;
        }
    }

    fn plays(ui: &Ui, playing: bool, off: Option<&str>) -> bool {
        let (name, icon) = if playing { ("Stop", Icon::Pause) } else { ("Play", Icon::Play) };
        Tool::new("material-play", icon, name, "Runs what moves in the material").switch(playing).off(off).show(ui)
    }

    pub(super) fn light_tool(&mut self, ui: &Ui, width: f32, icon: bool) {
        let on = Light::ALL.iter().position(|l| *l == self.light).unwrap_or(0);
        let tip = Tip::new("Light", "What lights the graph preview");
        let field = Combo::new("material-light", tip, Light::WORDS[on], width).bar();
        let field = if icon { field.icon(Icon::Light) } else { field };
        if let Some(n) = field.choose(ui, &Light::WORDS, on) {
            self.light = Light::ALL[n];
        }
    }

    fn subject_field(&mut self, cx: &Cx<'_, '_>, users: &[(TagId, String)]) {
        let shown = if self.chosen || users.is_empty() { on_words(cx.app, self.on) } else { "Finding what has it…".to_owned() };
        let tip = Tip::new("Shown on", "A ball, a flat sheet or any object of the level");
        let field = Combo::new("material-on", tip, &shown, SUBJECT_W).bar();
        let mut to = None;
        field.list(cx.ui, || to = self.places(cx.ui, cx.app, users));
        if let Some(to) = to {
            self.stand_on(to);
            (self.chosen, self.by_itself) = (true, false);
        }
    }

    /// The tools pinned above a docked preview.
    fn head(&mut self, cx: &mut Cx<'_, '_>, width: f32, users: &[(TagId, String)], ours: bool, swing: Option<f64>) {
        let ui = cx.ui;
        let utilities = 2.0 * size::TOOL + RETAIL_LIGHT_W;
        bar::pane_bar(ui, "material-preview-more", width, utilities, |end, _| match end {
            bar::End::Left => self.subject_field(cx, users),
            bar::End::Right if ours => {
                self.play_tool(ui);
                bar::next(ui);
                if Tool::new("material-lit", Icon::Light, "Light", "Switch between the chosen light and an evenly lit preview").switch(self.lit).show(ui) {
                    self.lit = !self.lit;
                }
                bar::next(ui);
                self.light_tool(ui, RETAIL_LIGHT_W, false);
            }
            bar::End::Right => {
                let playing = swing.is_some() && cx.app.object_clock.runs();
                if Self::plays(ui, playing, swing.is_none().then_some("Nothing in it moves by itself")) {
                    cx.app.object_clock.run(!playing);
                }
                bar::next(ui);
                let lit = cx.app.lit();
                if Tool::new("material-lit", Icon::Light, "Light", "Switch between lighting and plain colours").switch(lit).show(ui) {
                    cx.actions.push(cx.app.other_light());
                }
                bar::next(ui);
                lit_by::lit_from(cx, "material-lit-from", RETAIL_LIGHT_W, Bound::None, true);
            }
        });
    }

    /// Secondary controls in the preview's menu.
    fn settings(&mut self, cx: &mut Cx<'_, '_>, ours: bool, hurts: bool, swing: Option<f64>) {
        let ui = cx.ui;
        let parts = if ours { self.materials() } else { Vec::new() };
        let mut labels = vec!["Backdrop"];
        labels.extend((!ours).then_some("Brightness"));
        labels.extend((parts.len() > 1).then_some("Goes on"));
        labels.extend(swing.map(|_| "Time"));
        if hurts {
            labels.extend(["Health", "Shield"]);
        }
        let rows = Settings::new(ui, &labels);
        if ours {
            if let Some(backdrop) = rows.show(ui, "Backdrop", |width| lit_by::pick_backdrop(ui, "material-backdrop", width, self.graph_backdrop, false)) {
                self.graph_backdrop = backdrop;
            }
        } else {
            rows.show(ui, "Backdrop", |width| lit_by::backdrop(cx, "material-backdrop", width));
        }
        if !ours {
            rows.show(ui, "Brightness", |width| lit_by::brightness(cx, "material-brightness", width));
        }
        if parts.len() > 1 {
            let names: Vec<_> = std::iter::once("Every part").chain(parts.iter().map(|(_, words)| words.as_str())).collect();
            let on = self.part.and_then(|m| parts.iter().position(|(id, _)| *id == m)).map_or(0, |n| n + 1);
            let tip = Tip::new("Goes on", "Which parts wear this material");
            if let Some(n) = rows.show(ui, "Goes on", |width| {
                Combo::new("material-part", tip, names[on], width).choose(ui, &names, on)
            }) {
                self.part = n.checked_sub(1).map(|p| parts[p].0);
            }
        }
        if let Some(swing) = swing {
            rows.show(ui, "Time", |width| lit_by::time_field(cx, "material-time", width, swing));
        }
        if hurts {
            for (n, (id, name, does)) in [("material-health", "Health", "How whole the object is, 1 to 0"), ("material-shield", "Shield", "How full its shield is, 1 to 0")].into_iter().enumerate() {
                rows.show(ui, name, |width| {
                    Number::new(id, Tip::new(name, does), width).ends([0.0, 1.0]).step(0.01, 2).show(ui, &mut self.hurt[n])
                });
            }
        }
    }

    pub(super) fn part_count(&self) -> Option<usize> {
        let (_, Ok((_, mesh))) = self.stand.as_ref()? else { return None };
        matches!(self.on, OnShape::Object(_)).then(|| mesh.parts.iter()
            .filter(|p| self.part.is_none_or(|m| m == p.material)).count())
    }

    pub(super) fn selected_part(&self) -> Option<String> {
        let (_, Ok((_, mesh))) = self.stand.as_ref()? else { return None };
        Some(part_words(mesh, self.part?))
    }

    pub(super) fn choose_part(&mut self, material: u16) {
        self.part = (self.part != Some(material)).then_some(material);
    }

    /// The object's parts a graph can go on, by material.
    pub(super) fn materials(&self) -> Vec<(u16, String)> {
        let Some((_, Ok((_, mesh)))) = &self.stand else { return Vec::new() };
        let mut materials: Vec<u16> = mesh.parts.iter().map(|p| p.material).collect();
        materials.sort_unstable();
        materials.dedup();
        materials.into_iter().map(|m| (m, part_words(mesh, m))).collect()
    }

    /// The list of what there is to show it on. The one picked.
    fn places(&mut self, ui: &Ui, app: &App, users: &[(TagId, String)]) -> Option<OnShape> {
        let mut to = None;
        for (id, words, icon, on) in [("on-ball", "A ball", Icon::Material, OnShape::Sphere), ("on-sheet", "A flat sheet", Icon::Picture, OnShape::Quad)] {
            if MenuRow::new(id, words).icon(icon).check(self.on == on).show(ui) {
                to = Some(on);
            }
        }
        if !users.is_empty() {
            menu::group(ui, "Has this material");
            for (object, name) in users.iter().take(USERS) {
                if MenuRow::new(&format!("on-user-{:x}", object.0), words::leaf(name)).does(name).icon(Icon::Crate).check(self.on == OnShape::Object(*object)).show(ui) {
                    to = Some(OnShape::Object(*object));
                }
            }
        }
        menu::group(ui, "An object of the level");
        let now = if let OnShape::Object(id) = self.on { Some(id) } else { None };
        to = objects(ui, app, &mut self.typed, now).map(OnShape::Object).or(to);
        if to.is_some() {
            ui.close_current_popup();
        }
        to
    }

    /// Draws it with `program` on it, or without one as it is.
    fn paint(&mut self, gpu: &mut Gpu<'_>, program: &Option<Arc<Program>>, values: &[[f32; 4]], size: [u32; 2], backdrop: Backdrop) {
        let (Some(painter), Some((_, Ok((shape, _))))) = (&mut self.painter, &self.stand) else { return };
        let camera = disc::camera(self.on, shape.bounds, self.orbit.held, size);
        let look = Look {
            program: program.clone(),
            values: values.to_vec(),
            part: self.part,
            camera,
            grid: backdrop == Backdrop::Grid,
            light: self.light,
            lit: self.lit,
            seconds: self.seconds,
            hurt: self.hurt,
            size,
            came: self.came,
        };
        if self.drawn.as_ref() == Some(&look) {
            return;
        }
        let Some(target) = self.face.fit(gpu, size) else { return };
        let mut block = ObjectBlock { seconds: self.seconds, health: self.hurt[0], shield: self.hurt[1], ..self.light.block() };
        if !self.lit {
            block.light = [[1.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]];
            block.key_colour = [0.0; 3];
        }
        let shown = program.as_ref().map(|program| Shown { program, values, on: self.part });
        painter.draw_on(target, shape, shown, &camera, &block, BACKGROUND, look.grid);
        self.drawn = Some(look);
    }

    /// Puts the material on the part at `at`, or on every part again.
    fn pick_part(&mut self, at: [f32; 2], size: [u32; 2]) {
        let Some((_, Ok((shape, mesh)))) = &self.stand else { return };
        let camera = disc::camera(self.on, shape.bounds, self.orbit.held, size);
        let hit = part_at(mesh, &camera, at, size);
        self.part = hit.filter(|m| self.part != Some(*m) && mesh.parts.iter().any(|p| p.material != *m));
    }
}

/// The material of the triangle seen at `at` (0 to 1 from the top left).
fn part_at(mesh: &Mesh, camera: &Camera, at: [f32; 2], size: [u32; 2]) -> Option<u16> {
    let ray = camera.ray(at[0], at[1], size[0] as f32 / size[1].max(1) as f32);
    let corner = |i: usize| mesh.vertices.get(*mesh.indices.get(i)? as usize).map(|v| v.position);
    let mut best: Option<(f32, u16)> = None;
    for part in &mesh.parts {
        let (first, end) = (part.first as usize, (part.first + part.count) as usize);
        for i in (first..end).step_by(3) {
            let (Some(a), Some(b), Some(c)) = (corner(i), corner(i + 1), corner(i + 2)) else { continue };
            if let Some(far) = ray.triangle(&[a, b, c]).filter(|far| best.is_none_or(|(near, _)| *far < near)) {
                best = Some((far, part.material));
            }
        }
    }
    best.map(|(_, material)| material)
}

fn part_words(mesh: &Mesh, material: u16) -> String {
    let shader = mesh.shaders.iter().find(|(m, _)| *m == material).and_then(|(_, s)| s.as_deref());
    shader.map_or_else(|| format!("part {material}"), |s| words::leaf(s).to_owned())
}

fn on_words(app: &App, on: OnShape) -> String {
    match on {
        OnShape::Sphere => "On a ball".to_owned(),
        OnShape::Quad => "On a flat sheet".to_owned(),
        OnShape::Object(id) => match app.shown_tags().tag(id) {
            Some(t) => format!("On the {}", words::leaf(&t.name)),
            None => "On an object".to_owned(),
        },
    }
}

/// Asks for the pictures `program` draws from. Whether all of them are in.
fn fetch(painter: &mut Painter, app: &mut App, program: &Program, came: &mut u64) -> bool {
    let mut all = true;
    for path in painter.wants(program) {
        match app.art_image(&path) {
            Some(image) => {
                painter.take(&path, image.as_ref().ok());
                *came += 1;
            }
            None => all = false,
        }
    }
    all
}

/// A picture alone, as a program.
fn alone(path: &str) -> Option<(Program, Vec<[f32; 4]>)> {
    let mut doc = shader_edit::graph::Document::open(Graph::new("")).ok()?;
    let node = doc.graph().next_id();
    let kind = Kind::Texture { picture: path.to_owned(), repeat: true };
    doc.apply(&Op::Add { kind, at: [-240.0, 0.0] }).ok()?;
    let graph = doc.graph().showing(&End::new(node, "colour")).ok()?;
    Some((graph.compile().ok()?, graph.values()))
}

/// The sheet from straight above, its picture the way up it is stored and
/// across the whole width.
fn square_on(shape: &Shape) -> Camera {
    let mut camera = preview::framing(shape.bounds, -std::f32::consts::FRAC_PI_2, 1.57);
    let span = shape.bounds.1[0] - shape.bounds.0[0];
    camera.ortho = Some(Ortho { span, near: 0.01, far: camera.distance * 2.0 });
    camera
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_finds_the_part_it_is_on() {
        let mut mesh = Mesh::ball();
        let bounds = mesh.bounds;
        // Half of the ball is another material.
        let part = mesh.parts[0].clone();
        let half = part.count / 6 * 3;
        mesh.parts = vec![
            crate::app::graph_picture::Part { material: 1, count: half, ..part.clone() },
            crate::app::graph_picture::Part { material: 2, first: part.first + half, count: part.count - half, ..part },
        ];
        let look = disc::seen(OnShape::Sphere, bounds, [0.8, 1.4], 1.0, [200, 200]);
        let under = disc::seen(OnShape::Sphere, bounds, [0.8, -1.4], 1.0, [200, 200]);
        let [a, b] = [look, under].map(|c| part_at(&mesh, &c, [0.5, 0.5], [200, 200]));
        assert!(a.is_some() && b.is_some() && a != b, "{a:?} {b:?}");
        assert_eq!(part_at(&mesh, &under, [0.01, 0.01], [200, 200]), None, "past its edge");
    }

    /// What a disc material was put on by itself does not stay for a graph
    /// of our own; what someone picked does.
    #[test]
    fn a_graph_goes_on_a_ball_unless_one_was_picked() {
        let object = OnShape::Object(TagId(0xe000_0001));
        let mut p = Preview::new();
        (p.on, p.chosen, p.by_itself) = (object, true, true);
        p.settle_ours();
        assert_eq!(p.on, OnShape::Sphere);
        (p.on, p.chosen, p.by_itself) = (object, true, false);
        p.settle_ours();
        assert_eq!(p.on, object);
    }

    #[test]
    fn a_picture_alone_reads_that_picture() {
        let (program, _) = alone(r"objects\paint").unwrap();
        assert_eq!(program.pictures.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(), [r"objects\paint"]);
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Restart {
    orbit: OrbitRecord,
    typed: String,
    shape: String,
    object: Option<String>,
}

const RESTART: &str = "material preview";

impl Preview {
    /// One record per material. The subject uses a tag address so a saved
    /// datum cannot become a different object after a reload.
    pub(super) fn with_restart(&mut self, cx: &mut Cx<'_, '_>, identity: &str, draw: impl FnOnce(&mut Self, &mut Cx<'_, '_>)) {
        use crate::app::graph::Address;

        if let Some(record) = cx.studio.tags.open_preview::<Restart>(cx.app, RESTART, identity) {
            let on = match (record.shape.as_str(), record.object.as_deref()) {
                ("sphere", _) => Some(OnShape::Sphere),
                ("quad", _) => Some(OnShape::Quad),
                ("object", Some(address)) => match Address::parse(address) {
                    Ok(Address::Tag { key, .. }) => cx.app.shown_tags().tags().iter()
                        .find(|t| t.group == key.group && t.name.eq_ignore_ascii_case(&key.path))
                        .map(|t| OnShape::Object(t.id)),
                    _ => None,
                },
                _ => None,
            };
            if let Some(on) = on
                && let Some(orbit) = record.orbit.clone().orbit()
            {
                self.stand_on(on);
                self.orbit = orbit;
                self.typed = record.typed;
                self.chosen = true;
            } else {
                cx.app.info(format!("Restart: {identity} dropped a material camera whose subject or view no longer fits."));
            }
        }
        draw(self, cx);
        if self.chosen || self.whose.is_none() {
            let object = match self.on {
                OnShape::Object(id) => cx.app.shown_tags().tag(id).map(|t| {
                    Address::tag(&::tags::repo::TagKey::new(t.group, &t.name)).to_string()
                }),
                _ => None,
            };
            cx.studio.tags.keep_preview(RESTART, &Restart {
                orbit: self.orbit.into(),
                typed: self.typed.clone(),
                shape: self.on.id().to_owned(),
                object,
            });
        }
    }
}
