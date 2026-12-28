//! The Model page: the model brought in, put together here, or built by AI
//! from the sheet; its parts and what each is for; and what the game would
//! not take of it.

use std::sync::Arc;

use asset_flow::{Kind, Role, Way as Made};
use dear_imgui_rs::Ui;
use scenario_edit::geometry::Camera;

use super::concept::fitted;
use super::{Way, act, edit, nothing, say, ways};
use crate::app::asset_docs::{AssetAction, Loaded, STAND};
use crate::app::map_pack::Picture;
use crate::app::model_build::{Body, Inks};
use crate::app::model_view::Orbit;
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::marks::Over;
use crate::ui::kit::pad::Does;
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::{Stage, StageHit};
use crate::ui::kit::tabs;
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
    drawn: Option<((u64, Orbit, [u32; 2]), Arc<Picture>)>,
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
            let camera = self.body.orbit.camera(self.body.frame(), size);
            let key = (self.body.rev(), self.body.orbit, size);
            if self.drawn.as_ref().is_none_or(|(was, _)| *was != key) {
                let canvas = self.body.picture(&camera, size, Inks { ground: t::OVER_ANY, picked: t::MESH_FACE });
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

/// How the concept stands with the model.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Beside {
    Hidden,
    #[default]
    Corner,
    Beside,
}

#[derive(Default)]
pub(super) struct ModelPage {
    view: View,
    build: Build,
    beside: Beside,
}

impl ModelPage {
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        let (loaded, fault, building) = (open.loaded().cloned(), open.model_fault().map(str::to_owned), open.build.is_some());
        let ai = cx.app.asset_ai_work(id);
        let ai_off = cx.app.asset_ai_off();
        let sheet = if asset.concept.sheet.is_none() { Some("Make the model sheet on the Concept page first") } else { None };
        let mut dock = Dock::new(ui, area);
        let way = asset.model.way;
        match ways(ui, &mut dock, [
            Way { id: "asset-model-file", name: "Import", note: "A .glb, .gltf or .obj file", does: "Brings in a model. Each of its objects is a part", icon: Icon::Download, on: !building && way == Made::Import, off: None },
            Way { id: "asset-model-build", name: "Build here", note: "Draw it, pull it, join pieces", does: "Puts a model together of outlines you draw and parts of the game's", icon: Icon::Extrude, on: building || way == Made::Build, off: None },
            Way { id: "asset-model-ai", name: "AI from the concept", note: "Builds it from the model sheet", does: "Builds the model from the front, side, back and top", icon: Icon::Star, on: !building && way == Made::Ai, off: ai_off.or(sheet).or(ai.is_some().then_some("It is being built")) },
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
        if building {
            let Some(mut body) = cx.app.asset_docs.get_mut(id).ok().and_then(|o| o.build.take()) else { return };
            let mut refused = None;
            dock.fill(|area| self.build.stage_of(cx, &mut refused, &mut body, area));
            if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                open.build = Some(body);
                open.refused = refused.or(open.refused.take());
            }
            return;
        }
        // The concept is what it is held against: the sheet when there is
        // one.
        let concept = asset.concept.sheet.as_ref().map(|s| s.picture.clone()).or_else(|| asset.picture().map(|p| p.picture.clone()));
        let concept = concept.and_then(|rel| cx.app.asset_picture(id, &rel));
        if concept.is_some() {
            dock.top(size::PANE_TOOLS, |area| area.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |_| {
                let on = [Beside::Hidden, Beside::Corner, Beside::Beside].iter().position(|b| *b == self.beside).unwrap_or(1);
                let tips = ["Shows only the model", "Shows the concept over a corner of the model", "Shows the concept beside the model"];
                if let Some(at) = tabs::segmented_tips(ui, &["No concept", "In the corner", "Beside"], &tips, "asset-model-beside", on) {
                    self.beside = [Beside::Hidden, Beside::Corner, Beside::Beside][at];
                }
            }));
        }
        let concept_in = |cx: &mut Cx<'_, '_>, area: Area, picture: &Arc<Picture>| {
            fitted(area, [picture.width, picture.height]).draw(ui, |area| {
                let texture = cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-held-against"), picture);
                let tip = Tip::new("Concept", "What the model is held against");
                Stage { id: "asset-held-against", tip, picture: texture, icon: Icon::Picture, words: "", busy: false }.show_as(ui, area.size(), &[], None);
            });
        };
        if let Some(picture) = concept.as_ref().filter(|_| self.beside == Beside::Beside) {
            dock.left(Len::at_least(size::EMPTY_WIDTH), |area| concept_in(cx, area, picture));
        }
        dock.fill(|area| {
            let Some(loaded) = &loaded else {
                let (words, hint) = match (&fault, asset.kind) {
                    (Some(why), _) => ("The model does not read", why.as_str()),
                    (None, Kind::Vehicle) => ("No model yet", "Import one, build it here, or have AI make it from the concept"),
                    (None, _) => ("No model yet", "Import one, or build it here"),
                };
                return nothing(ui, area, Icon::Mesh, words, hint);
            };
            self.view.take(id, loaded);
            let Some(seen) = self.view.show(cx, area, "Click a part to pick it. Drag to turn it, scroll to go nearer", |_| true) else { return };
            if let Some(at) = seen.hit.at {
                let part = self.view.body.at(&seen.camera, seen.aspect, at).map(|(n, _)| n);
                self.view.body.pick(part);
            }
            let over = Over::new(seen.corner, seen.room);
            let [long, ..] = loaded.size();
            let picked = self.view.body.picked().and_then(|n| loaded.shapes.get(n));
            let name = picked.map_or_else(|| format!("{} triangles", thousands(loaded.triangles())), |p| p.name.clone());
            over.facts(ui, &name, &format!("{:.1} m long. The game takes {} triangles", long / asset_flow::doc::UNITS_PER_METRE, thousands(asset_flow::steps::TRIANGLES)));
            if let Some(picture) = concept.as_ref().filter(|_| self.beside == Beside::Corner) {
                let corner = area.inset(Stick::TopLeft, [size::EMPTY_WIDTH * 0.7, size::EMPTY_WIDTH * 0.5], Pad::all(space::EDGE));
                corner.overlay_controls(ui, "##asset-held-against", |area| concept_in(cx, area, picture));
            }
            if let Some(work) = &ai {
                let ([x, y], _) = area.corners();
                let words = if work.words.is_empty() { "Building the model" } else { &work.words };
                if feedback::picture_job(ui, [x, y, area.width(), area.height()], words, Button::new("asset-ai-stop", "Stop", "Leaves the model as it was")) {
                    act(cx, AssetAction::ModelAiStop(id));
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
