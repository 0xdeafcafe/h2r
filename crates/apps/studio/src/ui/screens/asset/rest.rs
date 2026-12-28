//! The pages of what an asset has beside its shape: materials, damage
//! states, effects and sounds. Each row says what it has of its own or what
//! lends it, and opens that where it is edited. And Try it: what is left,
//! and putting it in the level.

use std::sync::Arc;

use asset_flow::{Asset, Attach, Hurt, Kind, Look, State, Step, StepId, Way as Made};
use map::FourCC;

use super::concept::picture_file;
use super::model::View;
use super::steps::{icon, leaf, sentence};
use super::things::Things;
use super::{act, edit, go_to, nothing, say};
use crate::app::asset_docs::{AssetAction, Loaded, group_of};
use crate::app::shell::{Dest, LinkPage};
use crate::app::Action;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::{Change, Combo, Number, TagField, TagHit};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::screens::model::parts::property;
use crate::ui::shell::Cx;

const LIST: &str = "##asset-lends";
const WHEN: &str = "##asset-when";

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
const EFFECTS: [&str; 5] = ["exhaust", "dust", "hit", "explode", "headlamps"];
const SOUNDS: [&str; 6] = ["engine_idle", "engine_drive", "skid", "horn", "hit", "explode"];

const SHADER: FourCC = FourCC(*b"shad");
const EFFECT: FourCC = FourCC(*b"effe");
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
    state: Option<Hurt>,
}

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
        let loaded: Option<Arc<Loaded>> = open.loaded().cloned();
        if let Some(loaded) = &loaded {
            self.view.take(id, loaded);
            let mut view = std::mem::take(&mut self.view);
            view.show(cx, area, "Drag to turn it, scroll to go nearer", |_| true);
            self.view = view;
        } else if asset.kind == Kind::Skybox {
            self.sky(cx, id, &asset, area);
        } else {
            nothing(ui, area, icon(step), "No model yet", "Make the model first, and see it here");
        }
        if step == StepId::TryIt && loaded.is_some() {
            let off = cx.app.asset_try_off(id);
            let foot = area.pad(Pad::all(space::EDGE)).stick(Stick::Bottom, [size::START_CHOICES, size::button()]);
            foot.overlay_controls(ui, "##asset-try", |area| {
                let button = Button::new("asset-try", "Put it in the level", "Puts it in the open level's draft and starts trying it").icon(Icon::Play).tone(Tone::Primary);
                if button.width(area.width()).off(off.as_deref()).show(ui) {
                    act(cx, AssetAction::TryIt(id));
                }
            });
        }
    }

    /// A sky's own picture is what it is.
    fn sky(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset, area: Area) {
        let ui = cx.ui;
        let rel = asset.materials.get("sky").and_then(|m| m.colour.clone()).or_else(|| asset.picture().map(|p| p.picture.clone()));
        let Some(picture) = rel.and_then(|rel| cx.app.asset_picture(id, &rel)) else {
            return nothing(ui, area, Icon::Sky, "No sky picture yet", "Make one on the Concept page, or bring one in at the right");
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
            StepId::TryIt => left(cx, id),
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
                list.push(Attach { when, way: Made::Import, at: None, what: address });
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
            let on = self.state == Some(state);
            if Row::new(&format!("asset-hurt-{}", hurt_words(state)), hurt_words(state)).icon(Icon::Split).note(&note).list().selected(on, cx.focused).does("Picks it, to say what comes off").show(ui).clicked {
                self.state = Some(state);
            }
        }
        let Some(state) = self.state else {
            return say(ui, "Pick a state to say which parts come off when it begins.");
        };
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
            let hit = Row::new(&format!("asset-attached-{n}"), &sentence(&one.when)).icon(icon(step)).note(&leaf(&one.what)).list()
                .does("Opens it in its editor").trail_on_hover(Icon::Remove, "Take it off", "The effect or sound itself stays").show(ui);
            if hit.trail {
                out = Some(n);
            } else if hit.clicked {
                open = Some(one.what.clone());
            }
        }
        if list.is_empty() {
            say(ui, if effects { "None of its own yet." } else { "None of its own yet. Sounds you make in the Sound page can go here once they are in the game." });
        }
        if let Some(what) = open {
            go_to(cx, &what);
        }
        if let Some(n) = out {
            edit(cx, id, "Take one off", None, |a| drop(if effects { a.effects.remove(n) } else { a.sounds.remove(n) }));
        }
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            if column.put(|w| Button::new("asset-attach", if effects { "Add an effect" } else { "Add a sound" }, "Says what sets it off, then picks one of the game's").icon(Icon::Add).width(w).show(ui)) {
                menu::open_below(ui, WHEN, false);
            }
        }));
        let mut when = None;
        if let Some(_menu) = menu::popup(ui, WHEN) {
            let all: &[&str] = if effects { &EFFECTS } else { &SOUNDS };
            for one in all {
                if MenuRow::new(&format!("asset-when-{one}"), &sentence(one)).icon(icon(step)).show(ui) {
                    when = Some((*one).to_owned());
                }
            }
        }
        if let Some(when) = when {
            self.picking = Some(For::Attach(step, when));
            let groups: &[FourCC] = if effects { &[EFFECT] } else { &[SOUND, LOOP] };
            self.things.open(ui, cx.app, LIST, groups);
        }
    }
}

/// What is left before it goes in a level.
fn left(cx: &mut Cx<'_, '_>, id: u64) {
    let ui = cx.ui;
    let Ok(open) = cx.app.asset_docs.get(id) else { return };
    let all = open.steps();
    let mut go = None;
    let mut show = true;
    for (words, state) in [("Needed before the game takes it", State::Missing), ("Can wait", State::CanWait)] {
        let some: Vec<_> = all.iter().filter(|s| s.id != StepId::TryIt && s.state == state).collect();
        if some.is_empty() {
            continue;
        }
        band(ui, &format!("asset-left-{words}"), words, &some.len().to_string(), &mut show);
        for step in some {
            let why = step.faults.first().map_or("", |f| f.words.as_str());
            if Row::new(&format!("asset-left-{}", step.id.words()), step.id.words()).icon(icon(step.id)).note(why).list().does("Goes to this step").show(ui).clicked {
                go = Some(step.id);
            }
        }
    }
    let lent: Vec<(String, String)> = open.asset().borrowed.iter().map(|(s, f)| (s.clone(), f.clone())).collect();
    let off = cx.app.asset_try_off(id);
    if !lent.is_empty() {
        band(ui, "asset-left-lent", "From the game", &lent.len().to_string(), &mut show);
        for (n, (slot, from)) in lent.iter().enumerate() {
            if Row::new(&format!("asset-left-lent-{n}"), &sentence(slot)).note(&format!("From {}", leaf(from))).list().does("Opens what lends it").show(ui).clicked {
                go_to(cx, from);
            }
        }
    }
    if let Some(step) = go {
        act(cx, AssetAction::Step { id, step });
    }
    if let Some(why) = &off {
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| column.put(|w| words::paragraph(ui, why, crate::ui::kit::tokens::DIM, w))));
    }
}
