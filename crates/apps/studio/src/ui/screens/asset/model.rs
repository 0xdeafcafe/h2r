//! The Model page: the model brought in, put together here, or built by AI
//! from the sheet; its parts and what each is for; and what the game would
//! not take of it.

use std::sync::Arc;

use asset_flow::{Kind, Role, Way as Made};
use dear_imgui_rs::Ui;
use scenario_edit::geometry::{Camera, Ortho};

use super::concept::fitted;
use super::{Way, act, edit, nothing, say, ways};
use crate::app::asset_docs::{AssetAction, Comparison, Loaded, STAND};
use crate::app::map_pack::Picture;
use crate::app::model_build::{Body, Inks, Surface};
use crate::app::model_view::Orbit;
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, button_width};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::marks::Over;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pad::Does;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::{Stage, StageHit};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::model::build::Build;
use crate::ui::screens::model::parts::{property, thousands};
use crate::ui::shell::Cx;

/// The longest side the model is drawn at, in pixels.
const LONGEST: f32 = 1400.0;

pub(super) const ROLES: [(Role, &str); 6] = [
    (Role::Body, "Body"),
    (Role::Wheel, "Wheel"),
    (Role::TurretYaw, "Turret, turns"),
    (Role::TurretPitch, "Turret, tips"),
    (Role::Door, "Door"),
    (Role::Panel, "Panel"),
];

/// The model of an asset as it is drawn, and where from.
#[derive(Default)]
pub(super) struct View {
    of: Option<(u64, Arc<Loaded>)>,
    body: Body,
    surface: Surface,
    drawn: Option<((u64, Orbit, [u32; 2], bool, Surface), Arc<Picture>)>,
}

/// What was seen of the model this frame.
pub(super) struct Seen {
    pub hit: StageHit,
    pub camera: Camera,
    pub aspect: f32,
    pub corner: [f32; 2],
    pub room: [f32; 2],
    /// Where the pointer is, 0 to 1 from the top left.
    pub mouse: [f32; 2],
}

impl View {
    /// Whether `loaded` is another model than was drawn.
    pub(super) fn take(&mut self, id: u64, loaded: &Arc<Loaded>) {
        if self.of.as_ref().is_some_and(|(was, l)| *was == id && Arc::ptr_eq(l, loaded)) {
            return;
        }
        let same = self.of.as_ref().is_some_and(|(was, _)| *was == id);
        let orbit = self.body.orbit;
        self.body = loaded.body.clone();
        if same {
            self.body.orbit = orbit;
        }
        self.drawn = None;
        self.of = Some((id, loaded.clone()));
    }

    pub(super) fn body(&mut self) -> &mut Body {
        &mut self.body
    }

    pub(super) fn surface(&mut self, surface: Surface) {
        self.surface = surface;
    }

    /// Draws it over `area`. `steers`: a drag of it turns the model.
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, area: Area, tip: &str, steers: impl FnOnce(&Seen) -> bool) -> Option<Seen> {
        let ui = cx.ui;
        area.draw(ui, |area| {
            let room = area.size();
            let scale = ui.io().display_framebuffer_scale();
            let longest = (room[0] * scale[0]).max(room[1] * scale[1]).max(1.0);
            let by = (LONGEST / longest).min(1.0);
            let size = [0, 1].map(|i| (room[i] * scale[i] * by).round().max(1.0) as u32);
            let aspect = size[0] as f32 / size[1] as f32;
            let mut camera = self.body.orbit.camera(self.body.frame(), size);
            let perspective = self.of.as_ref().and_then(|(id, _)| cx.app.asset_docs.get(*id).ok()).is_none_or(|open| open.perspective);
            if !perspective {
                let (near, far) = camera.near_far();
                let span = 2.0 * camera.distance * (camera.fov_y * 0.5).tan() * aspect;
                camera.ortho = Some(Ortho { span, near, far });
            }
            let key = (self.body.rev(), self.body.orbit, size, perspective, self.surface);
            if self.drawn.as_ref().is_none_or(|(was, _)| *was != key) {
                let inks = Inks { ground: t::OVER_ANY, picked: t::MESH_FACE };
                let canvas = self.body.picture_as(&camera, size, inks, self.surface);
                self.drawn = Some((key, Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba })));
            }
            let picture = self.drawn.as_ref().and_then(|(_, p)| cx.studio.map_list.picture(cx.gpu, "asset-model", p));
            let hit = Stage { id: "asset-model", tip: Tip::new("The model", tip), picture, icon: Icon::Mesh, words: "", busy: false }
                .show_as(ui, room, &[], Some(Does { slides: true, picked: Some("Shows it whole") }));
            let (corner, _) = area.corners();
            let at = ui.io().mouse_pos();
            let seen = Seen { hit, camera, aspect, corner, room, mouse: [0, 1].map(|i| (at[i] - corner[i]) / room[i].max(1.0)) };
            let turns = steers(&seen);
            if hit.moved() {
                self.body.orbit.slide(&camera, room, hit.slid);
                self.body.orbit.turn(if turns { hit.turn } else { hit.flown }, hit.nearer);
                crate::perf::keep_drawing("the asset's model turned");
            }
            if hit.picked {
                self.body.fit();
            }
            seen
        })
    }
}

pub(super) fn projection(ui: &Ui, app: &mut crate::app::App, id: u64, control: &str, off: Option<&str>) {
    if let Ok(open) = app.asset_docs.get_mut(id) {
        let tip = Tip::new("Projection", "Orthographic keeps parallel edges and the same scale at every depth");
        let options = ["Perspective", "Orthographic"];
        let on = usize::from(!open.perspective);
        if let Some(at) = Combo::new(control, tip, options[on], button_width(ui, "Orthographic")).off(off).choose(ui, &options, on) {
            open.perspective = at == 0;
        }
    }
}

fn model_job(cx: &mut Cx<'_, '_>, id: u64, area: Area, words: &str, done: Option<f32>) {
    let ([x, y], _) = area.corners();
    let words = if words.is_empty() { "Building the model" } else { words };
    let stop = Button::new("asset-ai-stop", "Stop", "Leaves the model as it was");
    if feedback::picture_job_at(cx.ui, [x, y, area.width(), area.height()], words, done, stop) {
        act(cx, AssetAction::ModelAiStop(id));
    }
}

#[derive(Default)]
pub(super) struct ModelPage {
    view: View,
    build: Build,
    focus: Option<(u64, String)>,
}

impl ModelPage {
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        let requested = open.model_focus.clone();
        let mut comparison = open.model_comparison;
        let (loaded, fault, building) = (open.loaded().cloned(), open.model_fault().map(str::to_owned), open.build.is_some());
        let ai = cx.app.asset_ai_work(id);
        let ai_off = cx.app.asset_ai_off();
        let sheet = match (asset.picture(), &asset.concept.sheet) {
            (None, _) => Some("Pick a concept picture first"),
            (_, None) => Some("Make the model sheet on the Concept page first"),
            (_, Some(sheet)) if sheet.scale <= 0.0 => Some("Mark a known length on the model sheet first"),
            _ => None,
        };
        let ai_off = ai_off.or(sheet).or(ai.is_some().then_some("It is being built"));
        let mut dock = Dock::new(ui, area);
        let way = asset.model.way;
        let writer = if cx.app.asset_model_provider() == "claude" { "Claude draws the recipe" } else { "Codex draws the recipe" };
        match ways(ui, &mut dock, [
            Way { id: "asset-model-file", name: "Import", note: "A .glb, .gltf or .obj file", does: "Brings in a model. Each of its objects is a part", icon: Icon::Download, on: !building && way == Made::Import, off: None },
            Way { id: "asset-model-build", name: "Build here", note: "Draw it, pull it, join pieces", does: "Puts a model together of outlines you draw and parts of the game's", icon: Icon::Extrude, on: building || way == Made::Build, off: None },
            Way { id: "asset-model-ai", name: "AI from the concept", note: writer, does: "Builds the model from the front, side, back and top", icon: Icon::Star, on: !building && way == Made::Ai, off: ai_off },
        ]) {
            Some(0) => {
                let picked = cx.studio.dialogs.then(|| FileDialog::new().set_title("Import a model").add_filter("Model", &["glb", "gltf", "obj"]).pick_file()).flatten();
                if let Some(path) = picked {
                    act(cx, AssetAction::ModelFile { id, path });
                }
            }
            Some(1) => {
                if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                    // What was put together stays until it is made or left.
                    open.build = if building { None } else { Some(Body::default()) };
                }
            }
            Some(_) => act(cx, AssetAction::ModelAi(id)),
            None => {}
        }
        if building && ai.is_none() {
            let Some(mut body) = cx.app.asset_docs.get_mut(id).ok().and_then(|o| o.build.take()) else { return };
            let mut refused = None;
            dock.fill(|area| self.build.stage_of(cx, &mut refused, &mut body, area));
            if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                open.build = Some(body);
                open.refused = refused.or(open.refused.take());
            }
            return;
        }
        let concept = asset.picture().and_then(|p| cx.app.asset_picture(id, &p.picture));
        let sheet = asset.concept.sheet.as_ref().and_then(|s| cx.app.asset_picture(id, &s.picture));
        let model_off = loaded.is_none().then_some("Make the model first");
        dock.top(size::PANE_TOOLS, |area| area.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |_| {
            bar::word(ui, "Show");
            if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                let tip = Tip::new("Show", "Triangles shows the edges of every visible triangle");
                let options = ["Model", "Triangles"];
                let on = usize::from(open.show_triangles);
                if let Some(at) = Combo::new("asset-model-triangles", tip, options[on], button_width(ui, "Triangles")).off(model_off).choose(ui, &options, on) {
                    open.show_triangles = at == 1;
                }
                self.view.surface(if open.show_triangles { Surface::Triangles } else { Surface::Opaque });
            }
            ui.same_line_with_spacing(0.0, space::EDGE);
            projection(ui, cx.app, id, "asset-model-perspective", model_off);
            ui.same_line_with_spacing(0.0, space::EDGE);
            let compare = Button::new("asset-model-concept", "Concept", "Shows the concept over the model or beside it");
            if compare.off((concept.is_none() && sheet.is_none()).then_some("Pick a concept picture first")).show(ui) {
                menu::open_below(ui, "##asset-model-concept-list", false);
            }
            if let Some(_menu) = menu::popup(ui, "##asset-model-concept-list") {
                for (id, name, note, at) in [
                    ("asset-model-concept-hide", "Hide", "Shows only the model", Comparison::Hidden),
                    ("asset-model-concept-corner", "In the corner", "Shows the picked picture over a corner of the model", Comparison::Corner),
                    ("asset-model-concept-beside", "Beside", "Shows the model sheet or concept beside the model", Comparison::Beside),
                ] {
                    if MenuRow::new(id, name).does(note).show(ui) {
                        comparison = at;
                    }
                }
            }
        }));
        if let Ok(open) = cx.app.asset_docs.get_mut(id) {
            open.model_comparison = comparison;
        }
        let draft = asset.model.recipe.as_deref().and_then(|file| file.rsplit('/').nth(1)).and_then(|n| n.parse::<u32>().ok());
        let concept_in = |cx: &mut Cx<'_, '_>, area: Area, picture: &Arc<Picture>, words: &str| {
            fitted(area, [picture.width, picture.height]).draw(ui, |area| {
                let texture = cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-held-against-{words}"), picture);
                let tip = Tip::new(words, "What the model is held against");
                Stage { id: "asset-held-against", tip, picture: texture, icon: Icon::Picture, words: "", busy: false }.show_as(ui, area.size(), &[], None);
                let ([x, y], _) = area.corners();
                Over::new([x, y], area.size()).facts(ui, words, "");
            });
        };
        if let Some(picture) = sheet.as_ref().or(concept.as_ref()).filter(|_| comparison == Comparison::Beside) {
            let words = if sheet.is_some() { "Model sheet" } else { "Concept" };
            dock.left(Len::at_least(size::EMPTY_WIDTH), |area| concept_in(cx, area, picture, words));
        }
        dock.fill(|area| {
            let Some(loaded) = &loaded else {
                if let Some(work) = &ai {
                    nothing(ui, area, Icon::Mesh, "Building the model", "The model shows here when this draft is ready");
                    model_job(cx, id, area, &work.words, work.done);
                    return;
                }
                let (words, hint) = match (&fault, asset.kind) {
                    (Some(why), _) => ("The model does not read", why.as_str()),
                    (None, Kind::Vehicle) => ("No model yet", "Import one, build it here, or have AI make it from the concept"),
                    (None, _) => ("No model yet", "Import one, or build it here"),
                };
                return nothing(ui, area, Icon::Mesh, words, hint);
            };
            self.view.take(id, loaded);
            let target = requested.as_ref().and_then(|name| asset.part(name));
            let focus = target.map(|p| (id, p.name.clone()));
            if self.focus != focus {
                if let Some(part) = target {
                    let around = loaded.shapes.iter().find(|s| s.name == part.name).map(|s| (s.low, s.high)).unwrap_or_else(|| {
                        let radius = loaded.size().into_iter().fold(0.0, f32::max) * 0.18;
                        (part.pivot.map(|v| v - radius), part.pivot.map(|v| v + radius))
                    });
                    self.view.body.orbit.go_to(Some(around));
                } else if self.focus.as_ref().is_some_and(|(on, _)| *on == id) {
                    self.view.body.fit();
                }
                self.focus = focus;
            }
            let Some(seen) = self.view.show(cx, area, "Click a part to pick it. Drag to turn it, scroll to go nearer", |_| true) else { return };
            if let Some(at) = seen.hit.at {
                let part = self.view.body.at(&seen.camera, seen.aspect, at).map(|(n, _)| n);
                self.view.body.pick(part);
                if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                    open.model_focus = None;
                }
            }
            let over = Over::new(seen.corner, seen.room);
            if let Some(part) = target.and_then(|p| seen.camera.project(p.pivot, seen.aspect).map(|uv| (p, uv))) {
                let words = if loaded.shapes.iter().any(|s| s.name == part.0.name) { part.0.name.as_str() } else { "Stuck to the body" };
                over.named_points(ui, &[(words.to_owned(), part.1)], Some(words), None);
            }
            let [long, ..] = loaded.size();
            let picked = self.view.body.picked().and_then(|n| loaded.shapes.get(n));
            let name = picked.map(|p| p.name.clone()).or_else(|| draft.map(|n| format!("Draft {n}"))).unwrap_or_else(|| "Model".into());
            over.facts(ui, &name, &format!("{} triangles, {:.1} m long", thousands(loaded.triangles()), long / asset_flow::doc::UNITS_PER_METRE));
            if let Some(picture) = concept.as_ref().filter(|_| comparison == Comparison::Corner) {
                let corner = area.inset(Stick::TopLeft, [size::EMPTY_WIDTH * 0.7, size::EMPTY_WIDTH * 0.5], Pad::all(space::EDGE));
                corner.overlay_controls(ui, "##asset-held-against", |area| concept_in(cx, area, picture, "Concept"));
            }
            if let Some(work) = &ai {
                model_job(cx, id, area, &work.words, work.done);
            } else if way == Made::Ai && draft.is_some() {
                let another = Button::new("asset-model-another", "Make another draft", "Builds a new model from the chosen concept and sheet").icon(Icon::Star).off(ai_off);
                let slot = area.inset(Stick::BottomRight, [another.measured_width(ui), size::button()], Pad::all(space::EDGE));
                let mut pressed = false;
                slot.overlay_controls(ui, "##asset-model-another-job", |_| pressed = another.show(ui));
                if pressed {
                    act(cx, AssetAction::ModelAi(id));
                }
            }
        });
    }

    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        if let Some(mut body) = cx.app.asset_docs.get_mut(id).ok().and_then(|o| o.build.take()) {
            let mut refused = None;
            let off = self.build.side_of(cx, &mut refused, &mut body);
            let mut leaves = false;
            layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
                column.gap(space::EDGE);
                let make = Button::new("asset-build-make", "Make the model", "Makes one model of the pieces, each a part of it");
                if column.put(|w| make.tone(Tone::Primary).width(w).off(off.as_deref()).show(ui)) {
                    act(cx, AssetAction::ModelBuilt(id));
                }
                leaves = column.put(|w| Button::new("asset-build-leave", "Not this", "Goes back without the pieces. The model stays as it was").width(w).show(ui));
            }));
            if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                open.build = (!leaves).then_some(body);
                open.refused = refused.or(open.refused.take());
            }
            return;
        }
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        let Some(loaded) = open.loaded().cloned() else {
            return say(ui, "Nothing to check yet. What the game would not take of the model shows here.");
        };
        let facts = loaded.facts(&asset);
        self.good(ui, &facts);
        let mut show = true;
        band(ui, "asset-parts", "Parts", &loaded.shapes.len().to_string(), &mut show);
        let picked = self.view.body.picked();
        for (n, shape) in loaded.shapes.iter().enumerate() {
            let part = asset.part(&shape.name);
            let role = part.map_or(Role::Body, |p| p.role);
            let words = ROLES.iter().find(|r| r.0 == role).map_or("Body", |r| r.1);
            let row = format!("asset-part-{n}");
            if Row::new(&row, &shape.name).icon(Icon::Mesh).note(words).list().selected(picked == Some(n), cx.focused).does("Picks it, to say what it is").show(ui).clicked {
                self.view.body.pick(Some(n));
            }
        }
        if let Some(shape) = picked.and_then(|n| loaded.shapes.get(n)) {
            let role = asset.part(&shape.name).map_or(Role::Body, |p| p.role);
            let at = ROLES.iter().position(|r| r.0 == role).unwrap_or_default();
            let tip = Tip::new("What it is", "How the game moves it: a wheel spins, a turret turns");
            let mut to = None;
            property(ui, "asset-role", tip, "", None, |w| to = Combo::new("asset-role-field", tip, ROLES[at].1, w).choose(ui, &ROLES.map(|r| r.1), at));
            if let Some(to) = to {
                edit(cx, id, "What a part is", None, |a| {
                    if let Some(part) = a.model.parts.iter_mut().find(|p| p.name == shape.name) {
                        part.role = ROLES[to].0;
                    }
                });
            }
        }
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            column.gap(space::EDGE);
            if column.put(|w| Button::new("asset-turn", "Turn it a quarter", "The front is the end of the long arrow. Turns the model and its marks to the left").icon(Icon::Rotate).width(w).show(ui)) {
                act(cx, AssetAction::ModelTurn(id));
            }
            if column.put(|w| Button::new("asset-apart", "Take loose pieces apart", "Makes each piece that touches nothing a part of its own").icon(Icon::Split).width(w).show(ui)) {
                act(cx, AssetAction::ModelApart(id));
            }
        }));
        band(ui, "asset-bumps", "Shape it bumps with", "", &mut show);
        say(ui, match asset.model.bumps {
            None => "Automatic: made from the model.",
            Some(_) => "One of your own.",
        });
    }

    /// What is right about it.
    fn good(&self, ui: &Ui, facts: &asset_flow::Facts) {
        let all = [
            (facts.triangles <= asset_flow::steps::TRIANGLES, "Few enough triangles"),
            (facts.off_ground.abs() <= STAND, "Sits flat on the ground"),
            (facts.holes == 0, "No holes"),
            (facts.joined.is_empty(), "Each wheel is a part of its own"),
        ];
        let good: Vec<_> = all.iter().filter(|g| g.0).collect();
        let mut show = true;
        band(ui, "asset-good", "Good", &good.len().to_string(), &mut show);
        for (n, (_, words)) in good.iter().enumerate() {
            Row::new(&format!("asset-good-{n}"), words).icon(Icon::Done).list().show(ui);
        }
    }
}
