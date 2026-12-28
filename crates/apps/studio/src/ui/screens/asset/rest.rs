//! The pages of what an asset has beside its shape: materials, damage
//! states, effects and sounds. Each row says what it has of its own or what
//! lends it, and opens that where it is edited. And Try it: what is left,
//! and putting it in the level.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_flow::{Asset, Attach, Fix, Hurt, Kind, Look, State, Step, StepId, Way as Made};
use dear_imgui_rs::Key;
use map::FourCC;

use super::concept::picture_file;
use super::model::View;
use super::steps::{icon, leaf, sentence};
use super::things::Things;
use super::{act, edit, go_to, nothing, say};
use crate::app::asset_docs::{AssetAction, Loaded, group_of};
use crate::app::file_pictures::Seen;
use crate::app::map_pack::Picture;
use crate::app::model_build::Inks;
use crate::app::shell::{Dest, LinkPage};
use crate::app::Action;
use crate::play::try_it::{self, Kind as Trial, Op, Part};
use crate::ui::file_dialog::{FileDialog, NO_WINDOW};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{Shot, ShotSize};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, TagField, TagHit};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::kit::marks::Over;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::screens::model::parts::property;
use crate::ui::shell::Cx;

const LIST: &str = "##asset-lends";
const WHEN: &str = "##asset-when";
const WHEN_FILE: &str = "##asset-when-file";
pub(super) const PUT_HEIGHT: f32 = 2.0 * size::PANE_TOOLS + 2.0 * space::EDGE;

const LOOKS: [(Look, &str); 7] = [
    (Look::Paint, "Paint"),
    (Look::BareMetal, "Bare metal"),
    (Look::Rubber, "Rubber"),
    (Look::Cloth, "Cloth"),
    (Look::Glass, "Glass"),
    (Look::Glow, "Glows"),
    (Look::Shell, "Covenant shell"),
];

/// What sets an effect or a sound off, as the document writes it.
const EFFECTS: [&str; 7] = ["creation", "exhaust", "dust", "hit", "explode", "headlamps", "plasma_vent"];
const SOUNDS: [&str; 7] = ["engine_idle", "engine_drive", "skid", "horn", "hit", "explode", "suspension"];

const SHADER: FourCC = FourCC(*b"shad");
const EFFECT: FourCC = FourCC(*b"effe");
const LIGHT: FourCC = FourCC(*b"ligh");
const SOUND: FourCC = FourCC(*b"snd!");
const LOOP: FourCC = FourCC(*b"lsnd");

/// What the tag that is being picked is for.
#[derive(Clone, Debug, PartialEq)]
enum For {
    Shader(String),
    Borrow(String),
    Attach(StepId, String),
}

#[derive(Default)]
pub(super) struct Rest {
    view: View,
    things: Things,
    picking: Option<For>,
    /// The material whose row is picked.
    material: Option<String>,
    base: Option<(u64, Arc<Loaded>)>,
    states: BTreeMap<Option<Hurt>, StateModel>,
    trial_why: Option<String>,
    material_point: Option<(Arc<Loaded>, String, Option<[f32; 3]>)>,
}

struct StateModel {
    file: Option<String>,
    lost: BTreeSet<String>,
    model: Result<Arc<Loaded>, String>,
    thumbnail: Option<Arc<Picture>>,
}

const DAMAGE_STATES: [Option<Hurt>; 5] = [
    None, Some(Hurt::Minor), Some(Hurt::Medium), Some(Hurt::Major), Some(Hurt::Destroyed),
];

/// The slots `step` borrows.
fn slots(step: StepId) -> &'static str {
    match step {
        StepId::Physics => "_animations",
        StepId::Effects => "_effect",
        StepId::Sounds => "_sound",
        _ => "\0",
    }
}

/// What the game lends `step` of `asset`, and whose it is.
pub(super) fn borrowed(cx: &mut Cx<'_, '_>, asset: &Asset, step: StepId) {
    let lent: Vec<_> = asset.borrowed.iter().filter(|(slot, _)| slot.ends_with(slots(step))).collect();
    if lent.is_empty() {
        return;
    }
    let ui = cx.ui;
    let mut show = true;
    band(ui, "asset-borrowed", "From the game", &lent.len().to_string(), &mut show);
    let mut go = None;
    for (n, (slot, from)) in lent.into_iter().enumerate() {
        let id = format!("asset-borrowed-{n}");
        let note = format!("From {}", leaf(from));
        if Row::new(&id, &sentence(slot)).icon(icon(step)).note(&note).list().does("Opens what lends it. A change there changes it everywhere it is used").show(ui).clicked {
            go = Some(from.clone());
        }
    }
    if let Some(from) = go {
        go_to(cx, &from);
    }
}

fn hurt_words(state: Hurt) -> &'static str {
    match state {
        Hurt::Minor => "Minor",
        Hurt::Medium => "Medium",
        Hurt::Major => "Major",
        Hurt::Destroyed => "Destroyed",
    }
}

impl Rest {
    /// The model with what the step is about picked on it, over its rows.
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, step: StepId, area: Area) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        let selected = open.damage_preview;
        let loaded = open.loaded().cloned();
        let mut dock = Dock::new(ui, area);
        let vehicle_trial = step == StepId::TryIt && asset.kind == Kind::Vehicle;
        if vehicle_trial {
            dock.top(size::PANE_TOOLS, |area| self.try_tools(cx, id, area, loaded.is_none()));
        }
        if let Some(base) = &loaded {
            let damage = matches!(step, StepId::TryIt | StepId::Damage);
            if damage {
                let tiles = 5.0;
                let width = ((area.width() - (tiles + 1.0) * space::EDGE) / tiles).max(0.0);
                let height = Shot::pick_height_as(width, ShotSize::Shelf) + size::PANE_TOOLS + 2.0 * space::EDGE;
                dock.bottom(height, |area| self.damage_states(cx, id, &asset, base, selected, area));
            }
            dock.fill(|area| {
                if vehicle_trial
                    && let Some(tag) = cx.app.asset_placed_tag(id)
                {
                    match super::super::tag::try_it::show_trial_game(cx, area, tag) {
                        Ok(true) => return,
                        Ok(false) => {}
                        Err(why) => self.trial_why = Some(why),
                    }
                }
                let preview = if damage {
                    self.state_model(cx, id, &asset, base, selected).model.clone()
                } else {
                    Ok(base.clone())
                };
                match preview {
                    Ok(model) => {
                        self.view.take(id, &model);
                        let seen = self.view.show(cx, area, "Drag to turn it, scroll to go nearer", |_| true);
                        if vehicle_trial && let Some(seen) = seen {
                            let over = Over::new(seen.corner, seen.room);
                            super::super::tag::try_it::stage_fact(ui, area, Icon::Grid, "Flat ground");
                            if let Some(at) = self.first_unpainted(&asset, &model).and_then(|at| seen.camera.project(at, seen.aspect)) {
                                over.chip(ui, at, "No material", t::STAGE_GOLD);
                            }
                        }
                    }
                    Err(why) => nothing(ui, area, Icon::Split, "The damage mesh does not read", &why),
                }
            });
        } else if asset.kind == Kind::Skybox {
            dock.fill(|area| self.sky(cx, id, &asset, area));
        } else {
            dock.fill(|area| nothing(ui, area, icon(step), "No model yet", "Make the model first, and see it here"));
        }
    }

    fn first_unpainted(&mut self, asset: &Asset, model: &Arc<Loaded>) -> Option<[f32; 3]> {
        let name = model.facts(asset).materials.into_iter().find(|name| {
            asset.materials.get(name).is_none_or(|m| m.colour.is_none() && m.shader.is_none())
        })?;
        if self.material_point.as_ref().is_none_or(|(was, material, _)| !Arc::ptr_eq(was, model) || *material != name) {
            let scene = model.body.scene();
            let at = scene.materials.iter().position(|material| material.name == name).and_then(|n| {
                scene.meshes.iter().find_map(|mesh| {
                    let face = mesh.triangles.iter().find(|face| face.material == Some(n as u32))?;
                    let points = face.vertices.map(|i| mesh.positions[i as usize]);
                    Some(std::array::from_fn(|i| (points[0][i] + points[1][i] + points[2][i]) / 3.0))
                })
            });
            self.material_point = Some((model.clone(), name, at));
        }
        self.material_point.as_ref().and_then(|(_, _, at)| *at)
    }

    fn try_tools(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area, empty: bool) {
        let ui = cx.ui;
        let tag = cx.app.asset_placed_tag(id);
        let why = cx.app.asset_try_off(id);
        let v = &cx.app.pairing.trying;
        let active = v.on.filter(|(_, t)| Some(*t) == tag);
        let waiting = tag.is_some_and(|tag| Trial::ALL.into_iter().any(|kind| try_it::waits(cx.app, kind, tag)));
        let drive = active.is_some_and(|(kind, _)| kind == Trial::Drive);
        let stage = v.stage;
        let drive_off = if !drive { Some("Start a driving trial first") } else if !v.live || v.busy.is_some() || v.leaving { Some("Wait until the trial is ready") } else { None };
        let blocked = why.as_deref().or_else(|| tag.is_none().then_some("Put it in the level first"));
        let drive_start = tag.and_then(|tag| try_it::off(cx.app, Trial::Drive, tag));
        let hit_start = tag.and_then(|tag| try_it::off(cx.app, Trial::Damage, tag));
        let ongoing = (v.on.is_some() || waiting).then_some("End the current trial first");
        let mut op = None;
        area.draw(ui, |area| {
            bar::pane_bar(ui, "asset-try-tools", area.width(), size::FORM_INLINE_MIN, |end, _| {
                if end == bar::End::Right {
                    super::model::projection(ui, cx.app, id, "asset-try-perspective", empty.then_some("Make the model first"));
                    return;
                }
                if active.is_some() || waiting {
                    if Button::new("asset-test-stop", "Stop", "Ends this trial and puts you back").icon(Icon::Stop).show(ui)
                        || (cx.focused && ui.is_key_pressed(Key::Escape))
                    {
                        op = Some(Op::Stop);
                    }
                } else if Button::new("asset-test-drive", "Drive it", "Start a driving trial with this vehicle").icon(Icon::Play).tone(Tone::Primary)
                    .off(blocked.or(ongoing).or(drive_start.as_deref())).show(ui)
                {
                    op = tag.map(|tag| Op::Try { kind: Trial::Drive, tag, seat: None });
                }
                bar::gap(ui);
                for (id, icon, name, tip, part, needs_stage) in [
                    ("asset-test-ramp", Icon::Ramp, "Ramp", "Put the vehicle on the ramp", Part::Ramp, true),
                    ("asset-test-slope", Icon::Raise, "Slope", "Put the vehicle on the slope", Part::Slope, true),
                    ("asset-test-drop", Icon::Drop, "Drop", "Drop the vehicle above the test ground", Part::Drop, false),
                ] {
                    let off = drive_off.or((needs_stage && !stage).then_some("There is no room for a stage here"));
                    if Button::new(id, name, tip).icon(icon).off(off).show(ui) {
                        op = Some(Op::Go(part));
                    }
                    bar::next(ui);
                }
                if Button::new("asset-test-hit", "Hit it", "Start a trial with the vehicle as a target").icon(Icon::Target)
                    .off(blocked.or(ongoing).or(hit_start.as_deref())).show(ui)
                {
                    op = tag.map(|tag| Op::Try { kind: Trial::Damage, tag, seat: None });
                }
                bar::gap(ui);
                if Button::new("asset-test-again", "Start over", "Bring a fresh vehicle to the test ground").icon(Icon::Refresh).off(drive_off).show(ui) {
                    op = Some(Op::Again);
                }
            });
        });
        if let Some(op) = op {
            self.trial_why = try_it::request(cx.app, op).err();
        }
    }

    fn state_model(&mut self, cx: &Cx<'_, '_>, id: u64, asset: &Asset, base: &Arc<Loaded>, state: Option<Hurt>) -> &mut StateModel {
        if self.base.as_ref().is_none_or(|(was, model)| *was != id || !Arc::ptr_eq(model, base)) {
            self.base = Some((id, base.clone()));
            self.states.clear();
        }
        let file = state.and_then(|state| asset.damage.shown.range(..=state).next_back().map(|(_, file)| file)).cloned();
        let lost: BTreeSet<_> = asset.damage.loses.iter()
            .filter(|(begins, _)| state.is_some_and(|state| **begins <= state))
            .flat_map(|(_, parts)| parts.iter().cloned()).collect();
        if self.states.get(&state).is_some_and(|m| m.file != file || m.lost != lost) {
            self.states.remove(&state);
        }
        self.states.entry(state).or_insert_with(|| {
            let model = match &file {
                Some(path) => cx.app.asset_damage_model(id, path).map(|model| {
                    if lost.is_empty() { model } else { Arc::new(model.without(&lost)) }
                }),
                None if lost.is_empty() => Ok(base.clone()),
                None => Ok(Arc::new(base.without(&lost))),
            };
            StateModel { file, lost, model, thumbnail: None }
        })
    }

    fn damage_states(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset, base: &Arc<Loaded>, selected: Option<Hurt>, area: Area) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area.paint(t::PANE));
        dock.top(size::PANE_TOOLS, |area| area.draw(ui, |_| {
            let mut open = true;
            band(ui, "asset-damage-preview", "Damage states", "", &mut open);
        }));
        dock.fill(|area| {
            let area = area.pad(Pad::all(space::EDGE));
            let mut picked = None;
            for (state, cell) in DAMAGE_STATES.into_iter().zip(area.columns(&[Len::REST; 5], space::EDGE)) {
                let name = state.map_or("New", hurt_words);
                let note = format!("{:.0}%", state.map_or(1.0, Hurt::begins) * 100.0);
                let cache = self.state_model(cx, id, asset, base, state);
                let preview = cache.model.as_ref().ok();
                if cache.thumbnail.is_none() && let Some(model) = preview {
                    let pixels = [192, 120];
                    let camera = base.body.orbit.camera(base.body.frame(), pixels);
                    let canvas = model.body.picture(&camera, pixels, Inks { ground: Some(t::GROUND_LINE), picked: t::MESH_FACE });
                    cache.thumbnail = Some(Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba }));
                }
                let key = format!("asset-{id}-damage-{name}");
                let picture = cache.thumbnail.as_ref().and_then(|picture| {
                    cx.studio.map_list.picture(cx.gpu, &key, picture).map(|texture| (texture, [picture.width, picture.height]))
                });
                let tip = cache.model.as_ref().err().map_or("Show the model at this damage state", String::as_str);
                let card = Shot { id: &key, tip: Tip::new(name, tip), note: &note, picture, icon: Icon::Split, off: None };
                if cell.draw(ui, |cell| card.pick_as(ui, cell.width(), selected == state, "", ShotSize::Shelf)).is_some_and(|hit| hit.clicked) {
                    picked = Some(state);
                }
            }
            if let Some(state) = picked {
                let _ = cx.app.asset_damage_preview(id, state);
            }
        });
    }

    /// A sky's own picture is what it is.
    fn sky(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset, area: Area) {
        let ui = cx.ui;
        let rel = asset.materials.get("sky").and_then(|m| m.colour.clone()).or_else(|| asset.picture().map(|p| p.picture.clone()));
        let picture = match rel.map(|rel| cx.app.asset_picture_seen(id, &rel)) {
            Some(Seen::Is(picture)) => picture,
            Some(Seen::Reading) => return super::reads(ui, area),
            Some(Seen::Unreadable) | None => {
                return nothing(ui, area, Icon::Sky, "No sky picture yet", "Make one on the Concept page, or bring one in at the right");
            }
        };
        super::concept::fitted(area, [picture.width, picture.height]).draw(ui, |area| {
            let texture = cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-sky"), &picture);
            Small { id: "asset-sky", tip: Tip::new("The sky", "Its picture"), picture: texture, size: [picture.width, picture.height], on: false }.show_in(ui, area.size());
        });
    }

    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, id: u64, step: &Step) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let (asset, loaded) = (open.asset().clone(), open.loaded().cloned());
        match step.id {
            StepId::Materials => self.materials(cx, id, &asset, loaded.as_deref()),
            StepId::Damage => self.damage(cx, id, &asset),
            StepId::Effects | StepId::Sounds => self.attached(cx, id, &asset, step.id),
            StepId::TryIt => {
                left(cx, id);
                if let Some(why) = &self.trial_why {
                    say(ui, why);
                }
            }
            _ => {}
        }
        borrowed(cx, &asset, step.id);
        self.lends(cx, &asset, step.id);
        if let Some(address) = self.things.show(ui, LIST) {
            self.picked(cx, id, address);
        }
    }

    /// Another thing of the game lends what this step has none of.
    fn lends(&mut self, cx: &mut Cx<'_, '_>, asset: &Asset, step: StepId) {
        let slot = match (asset.kind, step) {
            (Kind::Vehicle, StepId::Effects) => "dust_effect",
            (Kind::Vehicle, StepId::Sounds) => "engine_sound",
            (Kind::Weapon, StepId::Effects) => "fire_effect",
            (Kind::Weapon, StepId::Sounds) => "fire_sound",
            _ => return,
        };
        let ui = cx.ui;
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            if column.put(|w| Button::new("asset-borrow", "Borrow from another", "Picks which of the game's lends these").width(w).show(ui)) {
                self.picking = Some(For::Borrow(slot.to_owned()));
                self.things.open(ui, cx.app, LIST, &[group_of(asset.kind)]);
            }
        }));
    }

    fn picked(&mut self, cx: &mut Cx<'_, '_>, id: u64, address: String) {
        match self.picking.take() {
            Some(For::Shader(name)) => edit(cx, id, "Material from the game", None, |a| {
                let m = a.materials.entry(name).or_default();
                (m.shader, m.way) = (Some(address), Made::Import);
            }),
            Some(For::Borrow(slot)) => {
                let ending = slot.rsplit('_').next().unwrap_or_default().to_owned();
                edit(cx, id, "Borrow from another", None, |a| {
                    // All of a step comes from one of the game's.
                    a.borrowed.iter_mut().filter(|(s, _)| s.ends_with(&ending)).for_each(|(_, from)| from.clone_from(&address));
                    a.borrowed.insert(slot, address);
                });
            }
            Some(For::Attach(step, when)) => edit(cx, id, if step == StepId::Effects { "Add an effect" } else { "Add a sound" }, None, |a| {
                let list = if step == StepId::Effects { &mut a.effects } else { &mut a.sounds };
                let binding = Attach { when, way: Made::Import, at: None, what: address };
                if let Some(old) = list.iter_mut().find(|old| old.when == binding.when && old.at.is_none()) {
                    *old = binding;
                } else {
                    list.push(binding);
                }
            }),
            None => {}
        }
    }

    fn materials(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset, loaded: Option<&Loaded>) {
        let ui = cx.ui;
        let mut names: Vec<String> = match (asset.kind, loaded) {
            (Kind::Skybox, _) => vec!["sky".to_owned()],
            (_, Some(loaded)) => loaded.facts(asset).materials,
            (_, None) => Vec::new(),
        };
        if names.is_empty() {
            return say(ui, "The model has no materials yet. Make the model first.");
        }
        names.dedup();
        let mut show = true;
        band(ui, "asset-materials", "Materials", &names.len().to_string(), &mut show);
        for (n, name) in names.iter().enumerate() {
            let has = asset.materials.get(name);
            let note = match has {
                Some(m) if m.shader.is_some() => format!("From {}", leaf(m.shader.as_deref().unwrap_or_default())),
                Some(m) if m.colour.is_some() => "Yours".to_owned(),
                _ => "Missing".to_owned(),
            };
            let on = self.material.as_ref() == Some(name);
            if Row::new(&format!("asset-material-{n}"), &sentence(name)).icon(Icon::Material).note(&note).list().selected(on, cx.focused).does("Picks it, to say what it is made of").show(ui).clicked {
                self.material = Some(name.clone());
            }
        }
        let name = self.material.clone().filter(|m| names.contains(m)).unwrap_or_else(|| names[0].clone());
        let now = asset.materials.get(&name).cloned().unwrap_or_default();
        band(ui, "asset-material-picked", &sentence(&name), "", &mut show);
        let at = LOOKS.iter().position(|l| l.0 == now.look).unwrap_or_default();
        let tip = Tip::new("Made of", "How it takes the light");
        let mut look = None;
        property(ui, "asset-look", tip, "", None, |w| look = Combo::new("asset-look-field", tip, LOOKS[at].1, w).choose(ui, &LOOKS.map(|l| l.1), at));
        if let Some(look) = look {
            edit(cx, id, "What it is made of", None, |a| a.materials.entry(name.clone()).or_default().look = LOOKS[look].0);
        }
        let mut hit = None;
        let tip = Tip::new("Shader", "One of the game's, used as it is");
        let path = now.shader.as_deref().and_then(|s| s.split_once(':')).map_or("", |(_, path)| path);
        property(ui, "asset-shader", tip, "", None, |w| {
            hit = TagField { id: "asset-shader-field", tip, icon: Icon::Material, path, class: "shad", missing: false, takes: &["shad"], width: w, change: Change::None, off: None }.show(ui);
            if matches!(hit, Some(TagHit::Pick)) {
                self.picking = Some(For::Shader(name.clone()));
                self.things.open(ui, cx.app, LIST, &[SHADER]);
            }
        });
        match hit {
            Some(TagHit::Open) => if let Some(shader) = &now.shader {
                go_to(cx, shader);
            },
            Some(TagHit::Clear) => edit(cx, id, "Take the shader off", None, |a| {
                if let Some(m) = a.materials.get_mut(&name) {
                    m.shader = None;
                }
            }),
            Some(TagHit::Drop(path)) => {
                let shader = if path.contains(':') { path } else { format!("shad:{path}") };
                edit(cx, id, "Material from the game", None, |a| a.materials.entry(name.clone()).or_default().shader = Some(shader));
            }
            _ => {}
        }
        if let Some(rel) = &now.colour
            && let Some(picture) = cx.app.asset_picture(id, rel)
        {
            let texture = cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-{rel}"), &picture);
            layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| column.put(|w| {
                Small { id: "asset-colour", tip: Tip::new("Its colours", rel), picture: texture, size: [picture.width, picture.height], on: false }.show_in(ui, [w, (w * 0.5).round()]);
            })));
        }
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            column.gap(space::EDGE);
            if column.put(|w| Button::new("asset-colour-own", "Use a picture of mine", "Copies it into the package as this material's colours").icon(Icon::FolderOpen).width(w).show(ui))
                && let Some(path) = picture_file(cx, "Colours of the material")
            {
                act(cx, AssetAction::Colour { id, material: name.clone(), path });
            }
            if column.put(|w| Button::new("asset-colour-paint", "Paint one", "Opens a blank page in Picture. Save it, then bring it in here").icon(Icon::Paint).width(w).show(ui)) {
                cx.actions.push(Action::Go(Dest::Key(LinkPage::NewPicture.key().into())));
            }
        }));
    }

    fn damage(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset) {
        let ui = cx.ui;
        let mut show = true;
        band(ui, "asset-damage", "Damage states", "", &mut show);
        let mut health = asset.damage.health.unwrap_or_default();
        let tip = Tip::new("Health", "How much it takes before it is destroyed. Nothing takes what the game's own have");
        let mut changed = false;
        property(ui, "asset-health", tip, if asset.damage.health.is_none() { "As the game's" } else { "" }, None, |w| {
            changed = Number::new("asset-health-field", tip, w).step(1.0, 0).ends([0.0, 10_000.0]).show(ui, &mut health);
        });
        if changed {
            edit(cx, id, "Health", Some("health"), |a| a.damage.health = (health > 0.0).then_some(health));
        }
        for state in Hurt::ALL {
            let loses = asset.damage.loses.get(&state).map_or(0, |l| l.len());
            let begins = format!("{:.0}%", state.begins() * 100.0);
            let note = match loses { 0 => begins, 1 => format!("{begins}, 1 part comes off"), n => format!("{begins}, {n} parts come off") };
            let on = cx.app.asset_docs.get(id).is_ok_and(|open| open.damage_preview == Some(state));
            if Row::new(&format!("asset-hurt-{}", hurt_words(state)), hurt_words(state)).icon(Icon::Split).note(&note).list().selected(on, cx.focused).does("Picks it, to say what comes off").show(ui).clicked {
                let _ = cx.app.asset_damage_preview(id, Some(state));
            }
        }
        let Some(state) = cx.app.asset_docs.get(id).ok().and_then(|open| open.damage_preview) else {
            return say(ui, "Pick a state to give it a mesh or choose which parts come off.");
        };
        let current = asset.damage.shown.get(&state);
        band(ui, "asset-damage-model", "Mesh for this state", "", &mut show);
        if let Some(path) = current {
            let row = Row::new("asset-damage-model-file", hurt_words(state)).icon(Icon::Mesh).note(path).list()
                .does("Shows the imported state mesh").trail_on_hover(Icon::Remove, "Remove the mesh", "Uses the original model and its parts that come off").show(ui);
            if row.trail {
                edit(cx, id, "Remove the damage mesh", None, |a| { a.damage.shown.remove(&state); });
            }
        }
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            if column.put(|w| Button::new("asset-damage-model-import", if current.is_some() { "Replace the mesh" } else { "Import a mesh" }, "Use a GLB, glTF or OBJ with the same origin and axes as the original model").icon(Icon::Download).width(w).off((!cx.studio.dialogs).then_some(NO_WINDOW)).show(ui))
                && let Some(path) = FileDialog::new().set_title("Mesh for the damage state").add_filter("Model", &["glb", "gltf", "obj"]).pick_file()
            {
                act(cx, AssetAction::DamageFile { id, state, path });
            }
        }));
        band(ui, "asset-loses", &format!("Comes off at {:.0}%", state.begins() * 100.0), "", &mut show);
        if asset.model.parts.len() < 2 {
            return say(ui, "The model is one part, so nothing can come off. Take its loose pieces apart on the Model page.");
        }
        for (n, part) in asset.model.parts.iter().enumerate() {
            let off = asset.damage.loses.get(&state).is_some_and(|l| l.contains(&part.name));
            let row = Row::new(&format!("asset-loses-{n}"), &part.name).tick(off).list().does("Whether it comes off when this state begins").show(ui);
            if row.clicked {
                edit(cx, id, "What comes off", None, |a| {
                    a.damage.way = Made::Build;
                    let list = a.damage.loses.entry(state).or_default();
                    if off {
                        list.remove(&part.name);
                    } else {
                        list.insert(part.name.clone());
                    }
                    if a.damage.loses.get(&state).is_some_and(|l| l.is_empty()) {
                        a.damage.loses.remove(&state);
                    }
                });
            }
        }
    }

    fn attached(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset, step: StepId) {
        let ui = cx.ui;
        let effects = step == StepId::Effects;
        let list = if effects { &asset.effects } else { &asset.sounds };
        let mut show = true;
        band(ui, "asset-attached", if effects { "Its own effects" } else { "Its own sounds" }, &list.len().to_string(), &mut show);
        let (mut open, mut out) = (None, None);
        for (n, one) in list.iter().enumerate() {
            let tag = one.what.contains(':');
            let tip = if tag || !effects { "Opens it in its editor" } else { "Your effect description in this package" };
            let note = if tag { leaf(&one.what) } else { format!("Yours, {}", one.what) };
            let hit = Row::new(&format!("asset-attached-{n}"), &sentence(&one.when)).icon(icon(step)).note(&note).list()
                .does(tip).trail_on_hover(Icon::Remove, "Take it off", "The effect or sound itself stays").show(ui);
            if hit.trail {
                out = Some(n);
            } else if hit.clicked && (tag || !effects) {
                open = Some(one.what.clone());
            }
        }
        if list.is_empty() {
            say(ui, "None of its own yet.");
        }
        if let Some(what) = open {
            if what.contains(':') {
                go_to(cx, &what);
            } else if let Err(why) = cx.app.asset_file(id, &what).and_then(|path| cx.app.mix_open(&path)) {
                cx.app.error(why);
            }
        }
        if let Some(n) = out {
            edit(cx, id, "Take one off", None, |a| drop(if effects { a.effects.remove(n) } else { a.sounds.remove(n) }));
        }
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            if column.put(|w| Button::new("asset-attach", if effects { "Add an effect" } else { "Add a sound" }, "Says what sets it off, then picks one of the game's").icon(Icon::Add).width(w).show(ui)) {
                menu::open_below(ui, WHEN, false);
            }
            if column.put(|w| Button::new("asset-attach-file", if effects { "Import an effect file" } else { "Import a sound file" },
                if effects { "Choose the event and your .effe.yaml description" } else { "Choose the event and your WAV or FLAC recording" })
                .icon(Icon::Download).width(w).off((!cx.studio.dialogs).then_some(NO_WINDOW)).show(ui))
            {
                menu::open_below(ui, WHEN_FILE, false);
            }
        }));
        if let Some(when) = event(ui, WHEN, step) {
            self.picking = Some(For::Attach(step, when.to_owned()));
            let groups: &[FourCC] = match (effects, when) {
                (true, "headlamps" | "exhaust") => &[EFFECT, LIGHT],
                (true, "dust") => &[FourCC(*b"foot")],
                (true, _) => &[EFFECT],
                (false, "engine_idle") => &[LOOP],
                (false, _) => &[SOUND],
            };
            self.things.open(ui, cx.app, LIST, groups);
        }
        if let Some(when) = event(ui, WHEN_FILE, step) {
            let file = if effects {
                FileDialog::new().set_title("Import an effect").add_filter("Effect description", &["yaml", "yml"]).pick_file()
            } else {
                FileDialog::new().set_title("Import a sound").add_filter("Sound", &["wav", "flac"]).pick_file()
            };
            if let Some(path) = file {
                act(cx, AssetAction::AttachmentFile { id, step, when: when.to_owned(), path });
            }
        }
    }
}

fn event(ui: &dear_imgui_rs::Ui, popup: &str, step: StepId) -> Option<&'static str> {
    let _menu = menu::popup(ui, popup)?;
    let all: &[&str] = if step == StepId::Effects { &EFFECTS } else { &SOUNDS };
    all.iter().copied().find(|one| MenuRow::new(&format!("asset-when-{one}"), &sentence(one))
        .does("Choose what sets it off").icon(icon(step)).show(ui))
}

pub(super) fn put(cx: &mut Cx<'_, '_>, id: u64, area: Area) {
    let ui = cx.ui;
    let off = cx.app.asset_put_off(id);
    let area = area.pad(Pad::all(space::EDGE));
    let mut dock = Dock::new(ui, area);
    dock.bottom(size::button(), |area| area.draw(ui, |area| {
        let button = Button::new("asset-try", "Put it in the level", "Puts the vehicle where it can be tried, or replaces the previous copy").icon(Icon::Play).tone(Tone::Primary);
        if button.width(area.width()).off(off.as_deref()).show(ui) {
            act(cx, AssetAction::TryIt(id));
        }
    }));
    if let Some(why) = &off {
        dock.rest().scroll(ui, "##asset-why-not-in-level", |column| {
            column.put(|width| words::paragraph(ui, why, t::DIM, width));
        });
    }
}

/// What is left before it goes in a level.
fn left(cx: &mut Cx<'_, '_>, id: u64) {
    let ui = cx.ui;
    let Ok(open) = cx.app.asset_docs.get(id) else { return };
    let all = open.steps();
    let asset = open.asset().clone();
    let mut action = None;
    let mut show = true;
    let mut needed = Vec::new();
    let mut waiting = Vec::new();
    for step in all.iter().filter(|s| s.id != StepId::TryIt) {
        let mut blocks = false;
        for fault in &step.faults {
            let row = (step.id, fault.words.clone(), fault.why.clone(), fault.fix.clone());
            if fault.stops {
                needed.push(row);
                blocks = true;
            } else {
                waiting.push(row);
            }
        }
        if !blocks && step.state == State::Missing {
            let missing: Vec<_> = step.rows.iter().filter(|(_, row)| *row == State::Missing).collect();
            if missing.is_empty() {
                needed.push((step.id, step.id.words().into(), "This step needs work".into(), None));
            } else {
                needed.extend(missing.into_iter().map(|(name, _)| (step.id, name.clone(), "It is missing".into(), None)));
            }
        }
    }
    if asset.kind == Kind::Vehicle {
        if !asset.sounds.iter().any(|a| a.when == "horn") {
            waiting.push((StepId::Sounds, "Horn".into(), "No sound yet".into(), None));
        }
        if !asset.effects.iter().any(|a| a.when == "headlamps") {
            waiting.push((StepId::Effects, "Headlamps".into(), "They light nothing up yet".into(), None));
        }
    }
    for (words, button, level, rows) in [
        ("Needed before the game takes it", "Fix", Level::Warning, needed),
        ("Can wait", "Add", Level::Info, waiting),
    ] {
        if rows.is_empty() { continue; }
        band(ui, &format!("asset-left-{button}"), words, &rows.len().to_string(), &mut show);
        for (n, (step, name, why, fix)) in rows.into_iter().enumerate() {
            let row = format!("asset-left-{button}-{n}");
            layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
                column.put(|width| {
                    bar::ends(ui, width, size::dialog_label(), |end| match end {
                        bar::End::Left => feedback::message(ui, level, &sentence(&name), (width - size::dialog_label()).max(0.0)),
                        bar::End::Right => {
                            if Button::new(&row, button, "Open the step that can put this right").show(ui) {
                                action = Some(match &fix {
                                    Some(fix) => AssetAction::Mend { id, fix: fix.clone() },
                                    None => AssetAction::Step { id, step },
                                });
                            }
                        }
                    });
                });
                column.put(|width| words::paragraph(ui, &why, t::DIM, width));
            }));
        }
    }
    let mut lent = BTreeMap::<&str, Vec<&str>>::new();
    for (slot, donor) in &asset.borrowed {
        lent.entry(donor).or_default().push(slot);
    }
    for (n, (donor, slots)) in lent.into_iter().enumerate() {
        band(ui, &format!("asset-left-lent-{n}"), &format!("From the {}", leaf(donor)), &slots.len().to_string(), &mut show);
        for (i, slot) in slots.into_iter().enumerate() {
            let step = if slot.ends_with("_animations") { StepId::Physics } else if slot.ends_with("_sound") { StepId::Sounds } else { StepId::Effects };
            layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| column.put(|width| {
                bar::ends(ui, width, size::dialog_label(), |end| match end {
                    bar::End::Left => {
                        if Row::new(&format!("asset-lent-source-{n}-{i}"), &sentence(slot)).icon(icon(step)).does("Open what lends it").show(ui).clicked {
                            go_to(cx, donor);
                        }
                    }
                    bar::End::Right => {
                        if Button::new(&format!("asset-lent-change-{n}-{i}"), "Change", "Go to the step that chooses what lends this").show(ui) {
                            action = Some(AssetAction::Step { id, step });
                        }
                    }
                });
            })));
        }
    }
    if let Some(action) = action {
        act(cx, action);
    }
}
