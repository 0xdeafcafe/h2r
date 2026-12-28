//! A new vehicle, weapon or skybox (docs/apps/studio/new-asset-flow.md): its
//! steps at the left, the page of the one in front in the middle with the
//! ways to do it over it, and what it has and what is wrong at the right.
//! What a page changes goes through `app::asset_docs`, so it is one step of
//! Undo.

use asset_flow::{Asset, Fix, Kind, State, Step, StepId};
use dear_imgui_rs::Ui;

use crate::app::asset_docs::{AssetAction, kind_word};
use crate::app::shell::{Dest, Doc, Page};
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{CHOICE, Card};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::model::parts::words_in;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

mod concept;
mod model;
mod physics;
mod rest;
mod sheet;
mod steps;
mod things;

const STEPS: &str = "asset-steps";
const SIDE: &str = "asset-side";

#[derive(Default)]
pub(super) struct AssetScreen {
    steps: steps::Steps,
    concept: concept::Concept,
    model: model::ModelPage,
    physics: physics::PhysicsPage,
    rest: rest::Rest,
}

/// The asset whose page is `page`.
fn on(page: Page) -> Option<u64> {
    match page {
        Page::Doc(Doc::Asset(id)) => Some(id),
        _ => None,
    }
}

fn act(cx: &mut Cx<'_, '_>, action: AssetAction) {
    cx.actions.push(Action::Asset(action));
}

/// Changes the document in one step called `words`. Changes of one field
/// that are made while it is held are one step.
fn edit(cx: &mut Cx<'_, '_>, id: u64, words: &str, field: Option<&str>, change: impl FnOnce(&mut Asset)) {
    let Ok(open) = cx.app.asset_docs.get(id) else { return };
    let mut next = open.asset().clone();
    change(&mut next);
    if next == *open.asset() {
        return;
    }
    let run = field.map(|f| f.bytes().fold(id.wrapping_mul(31) + 7, |n, b| n.wrapping_mul(0x100_0000_01b3) ^ u64::from(b)));
    act(cx, AssetAction::Edit { id, words: words.to_owned(), run, next: Box::new(next) });
}

/// Shows a tag of the game where its class is edited.
fn go_to(cx: &mut Cx<'_, '_>, address: &str) {
    cx.actions.push(Action::Go(Dest::Key(format!("tag:{address}"))));
}

/// One of the ways a step is done.
struct Way<'a> {
    id: &'a str,
    name: &'a str,
    note: &'a str,
    does: &'a str,
    icon: Icon,
    on: bool,
    off: Option<&'a str>,
}

/// The ways, side by side at the top of `dock`. The one pressed.
fn ways<const N: usize>(ui: &Ui, dock: &mut Dock<'_>, ways: [Way<'_>; N]) -> Option<usize> {
    let mut hit = None;
    each_way(ui, dock, ways, |n| hit = Some(n));
    hit
}

/// Run a card's press while it is still the anchor for a list below it.
fn each_way<const N: usize>(ui: &Ui, dock: &mut Dock<'_>, ways: [Way<'_>; N], mut picked: impl FnMut(usize)) {
    dock.top(CHOICE + 2.0 * space::EDGE, |area| {
        let area = area.paint(crate::ui::kit::tokens::WINDOW).pad(Pad::all(space::EDGE));
        area.draw(ui, |area| {
            layout::tiles(ui, area.width(), [1.0, CHOICE], space::EDGE, N, |n, cell| {
                let way = &ways[n];
                let card = Card { id: way.id, tip: Tip::new(way.name, way.does), note: way.note, picture: None, icon: way.icon, selected: way.on, off: way.off };
                if card.choice(ui, cell.width()).clicked {
                    picked(n);
                }
            });
        });
    });
}

/// What stands in the place of a page's picture.
fn nothing(ui: &Ui, area: Area, icon: Icon, words: &str, hint: &str) {
    area.draw(ui, |area| feedback::empty(ui, "asset-nothing", icon, words, hint, None, area.size()));
}

/// A picture whose file is not in yet.
fn reads(ui: &Ui, area: Area) {
    area.draw(ui, |_| crate::ui::kit::words::muted(ui, "The picture is being read"));
}

fn fix_words(fix: &Fix) -> (String, &'static str) {
    match fix {
        Fix::Cut(most) => (format!("Cut down to {}", crate::ui::screens::model::parts::thousands(*most)), "Takes away the triangles that show least"),
        Fix::Split(_) => ("Cut it off".into(), "Makes the loose piece that is there a part of its own"),
        Fix::Paint(_) => ("Show me".into(), "Goes to its row on the Materials page"),
        Fix::Guess => ("Put them on".into(), "Puts the marks that are missing where the model says they are"),
        Fix::WayIn(_) => ("Put one beside it".into(), "Puts the place a player gets in from on the ground beside the seat"),
        Fix::Go(_) => ("Show me".into(), "Goes to that step"),
    }
}

/// What is wrong in `step`, each with the button that mends it.
fn faults(cx: &mut Cx<'_, '_>, id: u64, step: &Step) {
    if step.faults.is_empty() {
        return;
    }
    let ui = cx.ui;
    let mut open = true;
    let head = if step.faults.len() == 1 { "Fix this" } else { "Fix these" };
    band(ui, "asset-fix", head, &step.faults.len().to_string(), &mut open);
    let mut run = None;
    layout::column(ui, |column| {
        column.inset(Pad::all(space::EDGE), |column| {
            column.gap(2.0 * space::EDGE);
            for (n, fault) in step.faults.iter().enumerate() {
                let mended = fault.fix.as_ref().map(fix_words);
                let ids = [format!("asset-fix-{n}"), format!("asset-fix-show-{n}")];
                let mut buttons = Vec::new();
                if let Some((words, does)) = &mended {
                    let lone = step.faults.len() == 1;
                    buttons.push(Button::new(&ids[0], words, does).tone(if lone { Tone::Primary } else { Tone::Plain }));
                }
                let part = match &fault.fix {
                    Some(Fix::Split(part)) => Some(part),
                    _ => None,
                };
                if part.is_some() {
                    buttons.push(Button::new(&ids[1], "Show me", "Shows where this part turns in the model"));
                }
                match column.put(|w| feedback::fault(ui, Level::Warning, &steps::sentence(&fault.words), &fault.why, &buttons, w)) {
                    Some(0) => run = fault.fix.clone().map(|fix| AssetAction::Mend { id, fix }),
                    Some(_) => {
                        if let Ok(open) = cx.app.asset_docs.get_mut(id) {
                            open.model_focus = part.cloned();
                        }
                    }
                    None => {}
                }
            }
            let mends = step.faults.iter().filter(|f| f.fix.as_ref().is_some_and(|f| !matches!(f, Fix::Go(_) | Fix::Paint(_)))).count();
            if mends > 1 {
                let words = if mends == 2 { "Fix both".to_owned() } else { format!("Fix all {mends}") };
                if column.put(|w| Button::new("asset-fix-all", &words, "Does each of these in one undo step").big().tone(Tone::Primary).width(w).show(ui)) {
                    run = Some(AssetAction::MendAll { id, step: step.id });
                }
            }
        });
    });
    if let Some(action) = run {
        act(cx, action);
    }
}

/// The step after `step`, of those there are.
fn after(all: &[Step], step: StepId) -> Option<StepId> {
    let at = all.iter().position(|s| s.id == step)?;
    all.get(at + 1).map(|s| s.id)
}

impl AssetScreen {
    fn side(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let (step, all) = (open.step, open.steps());
        let Some(now) = all.iter().find(|s| s.id == step).cloned() else { return };
        let refused = open.refused.clone();
        let next = after(&all, step);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        if let Some(next) = next {
            dock.bottom(size::button() + 2.0 * space::EDGE, |area| {
                area.pad(Pad::all(space::EDGE)).draw(ui, |area| {
                    let words = format!("Next: {}", next.words());
                    let done = now.state != State::Missing;
                    let button = Button::new("asset-next", &words, "Goes to the next step. You can come back to this one").width(area.width()).key(Bound::Own("Cmd+Return"));
                    if button.tone(if done { Tone::Primary } else { Tone::Plain }).show(ui) {
                        act(cx, AssetAction::Step { id, step: next });
                    }
                });
            });
        } else if step == StepId::TryIt {
            dock.bottom(rest::PUT_HEIGHT, |area| rest::put(cx, id, area));
        }
        let rest = dock.rest();
        rest.scroll(ui, "##asset-side", |column| {
            column.put(|_| {
                if let Some(why) = &refused {
                    layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |c| c.put(|w| feedback::message(ui, Level::Error, why, w))));
                }
                faults(cx, id, &now);
                match step {
                    StepId::Concept => self.concept.side(cx, id),
                    StepId::Model => self.model.side(cx, id),
                    StepId::Physics => self.physics.side(cx, id),
                    _ => self.rest.side(cx, id, &now),
                }
            });
        });
    }

    /// The keys every step has.
    fn keys(cx: &mut Cx<'_, '_>, id: u64) {
        use dear_imgui_rs::Key;
        let ui = cx.ui;
        let io = ui.io();
        if !cx.focused || crate::ui::interact::text_active(ui) || !(io.key_ctrl() || io.key_super()) || !ui.is_key_pressed(Key::Enter) {
            return;
        }
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        if let Some(step) = after(&open.steps(), open.step) {
            act(cx, AssetAction::Step { id, step });
        }
    }
}

impl Screen for AssetScreen {
    fn id(&self) -> &'static str {
        "asset"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        on(page).is_some_and(|id| app.asset_docs.get(id).is_ok())
    }

    fn panes(&self, _: &App) -> Vec<Pane> {
        vec![Pane::new(STEPS, "Steps", Icon::List, Place::Left), Pane::new(SIDE, "Step", Icon::Info, Place::Right)]
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some(STEPS),
            Place::Right => Some(SIDE),
            _ => None,
        }
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        let open = app.asset_docs.get(on(app.front_page())?).ok()?;
        match id {
            STEPS => Some(format!("New {}", kind_word(open.asset().kind))),
            SIDE if open.step == StepId::Model => Some("Check the model".into()),
            SIDE if open.step == StepId::TryIt => Some("What is left".into()),
            SIDE => Some(open.step.words().to_owned()),
            _ => None,
        }
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        let Some(id) = on(cx.page) else { return };
        match pane {
            STEPS => self.steps.draw(cx, id),
            SIDE => self.side(cx, id),
            _ => {}
        }
    }

    fn bars(&self, _: &App) -> Bars {
        Bars::default()
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(id) = on(cx.page) else { return };
        let ui = cx.ui;
        // What was held is let go of: the next change is another step.
        if !ui.is_any_item_active() && !ui.is_mouse_down(dear_imgui_rs::MouseButton::Left)
            && let Ok(open) = cx.app.asset_docs.get_mut(id)
        {
            open.history.end_run();
        }
        Self::keys(cx, id);
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let step = open.step;
        let area = Area::here(ui, cx.room);
        area.draw(ui, |area| match step {
            StepId::Concept => self.concept.document(cx, id, area),
            StepId::Model => self.model.document(cx, id, area),
            StepId::Physics => self.physics.document(cx, id, area),
            step => self.rest.document(cx, id, step, area),
        });
    }

    fn status(&self, app: &App) -> Status {
        let Some(open) = on(app.front_page()).and_then(|id| app.asset_docs.get(id).ok()) else { return Status::default() };
        let asset = open.asset();
        let mut cells = Vec::new();
        let mut cell = |id, words: String, does| cells.push(Cell { id, words, does, acts: false });
        let hint = match open.step {
            StepId::Concept => {
                let sends = asset.concept.like.len();
                let pictures = if sends == 1 { "1 picture".to_owned() } else { format!("{sends} pictures") };
                let to = if app.imagegen.source_name() == "codex" { "Codex" } else { "the picture maker" };
                cell("asset-sends", if sends == 0 { format!("Sends your words to {to}") } else { format!("Sends your words and {pictures} to {to}") }, "What leaves this computer when you press Make");
                if asset.concept.tries.is_empty() { "Say what you want, or bring a picture of your own." } else { "Left and Right look at each one. Return uses it for the model." }
            }
            StepId::Model => {
                let wrong = open.steps().iter().find(|s| s.id == StepId::Model).map_or(0, |s| s.faults.len());
                if wrong > 0 {
                    cell("asset-to-fix", format!("{wrong} to fix"), "What is wrong with the model");
                }
                if asset.model.file.is_none() { "Import a model, build one here, or have AI make it from the concept." } else { "Click a part to pick it. You can go on and come back to fix these." }
            }
            StepId::Physics => {
                let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
                cell("asset-seats", count(asset.physics.seats().count(), "seat"), "Places to sit");
                cell("asset-wheels", count(asset.physics.wheels().count(), "wheel"), "Wheels it stands on");
                "Drag a mark to move it. Click one to see its numbers."
            }
            StepId::TryIt => "Put it in the open level and see how it goes.",
            _ => "What it has of its own, and what the game lends it until then.",
        };
        Status { hint: hint.to_owned(), cells }
    }
}

/// A line for a page that has nothing to say yet.
fn say(ui: &Ui, words: &str) {
    words_in(ui, words);
}

fn needs_model(asset: &Asset) -> Option<&'static str> {
    (asset.kind != Kind::Skybox && asset.model.file.is_none()).then_some("Make the model first")
}
