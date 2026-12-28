//! What Properties says of the flow: the link that is picked, the ways
//! between two screens, and, of any screen, where it goes and what opens it.

use std::cell::RefCell;
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::sheet::{said, told};
use super::{FlowView, Route};
use crate::app::Action;
use crate::app::menus::{MenusAction, WalkStep};
use crate::app::pieces::Front;
use crate::app::ui_flow::{Graph, How, To};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::facts::{self, fact};
use crate::ui::screens::parts::{button, says, words_in};
use crate::ui::shell::Cx;

/// The ways listed at once: the rest is one more press away.
const LISTED: usize = 20;

/// The steps that show a way: each screen with the button that leaves it.
/// None when one of them has no picture.
fn steps(graph: &Graph, route: &Route) -> Option<Vec<WalkStep>> {
    let way = route.found.ways.get(route.on)?;
    let mut out = Vec::with_capacity(way.len() + 1);
    for step in way {
        // A place at the start is only where the way begins.
        let Some(screen) = graph.screens[step.from].front() else {
            if step.from == route.from {
                continue;
            }
            return None;
        };
        // What comes after a colon is the case, and no button.
        let press = step.link.map_or("B", |n| graph.links[n].port());
        let press = press.split(':').next().unwrap_or(press).to_owned();
        out.push(WalkStep { screen, press: Some(press) });
    }
    out.push(WalkStep { screen: graph.screens[route.to].front()?, press: None });
    Some(out)
}

/// The icon of a link: whether it is known.
fn icon(how: How) -> Icon {
    if how == How::Guess { Icon::Help } else { Icon::Forward }
}

/// The name of where `to` goes.
fn goal(graph: &Graph, to: &To) -> String {
    match to {
        To::Screen(n) => graph.screens[*n].name.clone(),
        To::Missing(id) => format!("{id}, which isn't there"),
        To::Back => "Back".to_owned(),
        To::Stays => "Stays here".to_owned(),
        To::Unread => "Nobody has read it".to_owned(),
    }
}

impl FlowView {
    /// A link is picked, or two screens: Properties is the flow's.
    pub(crate) fn picked(&self) -> bool {
        self.edge.is_some() || self.route.is_some()
    }

    pub(crate) fn properties(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        scroll(ui, "##menu-flow-side", room, || {
            if let Some(link) = self.edge {
                self.link_facts(cx, link);
            } else if self.route.is_some() {
                self.ways(cx);
            }
        });
        // Its list opens in the pane, and not in what scrolls.
        if let Some(link) = self.asked.take() {
            self.choose(ui, link);
        }
        self.list_here(cx);
    }

    fn link_facts(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        let ui = cx.ui;
        let graph = self.graph.clone();
        let link = &graph.links[n];
        if !band(ui, "flow-link", &said(link), "") {
            return;
        }
        fact(ui, "flow-from", "From", "The screen the button is on", &graph.screens[link.from].name);
        let press = if link.press == "event" { "Comes by itself" } else { &link.press };
        fact(ui, "flow-press", "Press", "The button of the pad, or that it comes without one", press);
        if let Some(row) = &link.row {
            fact(ui, "flow-row", "Row", "The button's id on the screen", row);
        }
        fact(ui, "flow-to", "Goes to", "The screen it opens", &goal(&graph, &link.to));
        fact(ui, "flow-how", "Known", "How this link is known", link.how.words());
        if !link.at.is_empty() {
            fact(ui, "flow-at", "Read at", "The address in the game's code, or the file", &link.at);
        }
        if !link.note.is_empty() {
            words_in(ui, &link.note);
        }
        let why = link.fixed();
        if let Some(why) = &why {
            says(ui, Level::Info, why);
        }
        if button(ui, Button::new("flow-send-side", "Send it elsewhere\u{2026}", "Chooses the screen this button opens").icon(Icon::Link).off(why.as_deref())) {
            self.asked = Some(n);
        }
        if let Some(was) = link.was
            && button(ui, Button::new("flow-reset-side", "Send it where the game does", "Takes it out of the package").icon(Icon::Back))
        {
            self.send(cx, n, was.to_owned());
        }
        if let To::Screen(to) = link.to {
            if button(ui, Button::new("flow-follow-side", "Go where it goes", "Picks the screen it opens").icon(Icon::Forward)) {
                self.pick(cx, to);
            }
            let off = cx.app.flow_open_off(&graph.screens[to]);
            if button(ui, Button::new("flow-in-game-side", "Open it in the game", "Opens the screen on the main menu of the game that runs, as its file is here").icon(Icon::Play).off(off.as_deref())) {
                cx.actions.push(Action::Menus(MenusAction::InGame(graph.screens[to].id.clone())));
            }
        }
    }

    fn ways(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let graph = self.graph.clone();
        let Some(route) = &self.route else { return };
        let (from, to) = (route.from, route.to);
        let count = route.found.ways.len();
        let title = format!("{} to {}", graph.screens[from].name, graph.screens[to].name);
        if !band(ui, "flow-ways", &title, &count.to_string()) {
            return;
        }
        let mut on = None;
        let walk = steps(&graph, route);
        if count == 0 {
            says(ui, Level::Warning, "No press of either, and none between, leads there");
        } else {
            let why = walk.is_none().then_some("The way goes through a place in the game, or a screen only Rust draws, which has no picture");
            if button(ui, Button::new("flow-walk", "Walk it", "Plays the way: each screen opens, its button is pressed, and the next one comes").icon(Icon::Play).tone(Tone::Primary).off(why))
                && let Some(steps) = walk
            {
                cx.actions.push(Action::Menus(MenusAction::Walk(steps)));
            }
        }
        let turn = button(ui, Button::new("flow-turn", "The other way round", "Finds the ways back").icon(Icon::Repeat));
        let first = route.on / LISTED * LISTED;
        for (n, way) in route.found.ways.iter().enumerate().skip(first).take(LISTED) {
            let words = self.trail(route, n);
            let presses = if way.len() == 1 { "1 press".to_owned() } else { format!("{} presses", way.len()) };
            if Row::new(&format!("flow-way-{n}"), &words).icon(Icon::Path).note(&presses).does(&words).selected(n == route.on, cx.focused).list().show(ui).clicked {
                on = Some(n);
            }
        }
        if count > first + LISTED && button(ui, Button::new("flow-more", "Longer ways", "Lists the next ones")) {
            on = Some(first + LISTED);
        }
        if first > 0 && button(ui, Button::new("flow-less", "Shorter ways", "Lists the ones before")) {
            on = Some(first - LISTED);
        }
        if let Some(way) = route.found.ways.get(route.on)
            && band(ui, "flow-steps", "Its presses", &way.len().to_string())
        {
            for (n, step) in way.iter().enumerate() {
                let (words, does) = match step.link {
                    Some(l) => (said(&graph.links[l]), told(&graph, &graph.links[l])),
                    None => ("B  Back".to_owned(), "Goes back to a screen that opened it".to_owned()),
                };
                let to = &graph.screens[step.to].name;
                Row::new(&format!("flow-step-{n}"), &words).icon(step.link.map_or(Icon::Back, |l| icon(graph.links[l].how))).note(to).does(&does).list().show(ui);
            }
        }
        if route.found.more {
            words_in(ui, "There are longer ways too: these are the shortest");
        }
        if turn {
            self.go(to, from);
        } else if let Some(on) = on {
            if let Some(route) = &mut self.route {
                route.on = on;
            }
            self.show_way(true);
        }
    }
}

/// Where a screen's buttons go and what opens it, as a band of its
/// Properties. A press on a row picks the screen at its other end.
pub(in crate::ui) fn goes_to(cx: &mut Cx<'_, '_>, screen: &Front) {
    let ui = cx.ui;
    let graph = cx.app.ui_flow();
    let Some(n) = graph.find(screen) else { return };
    let mut to = None;
    let out: Vec<_> = graph.buttons(n).collect();
    let into: Vec<_> = graph.openers(n).collect();
    if band(ui, "flow-goes", "Goes to", &out.len().to_string()) {
        for (i, link) in &out {
            let words = said(link);
            let other = goal(&graph, &link.to);
            if row(ui, &format!("flow-goes-{i}"), &words, &other, &told(&graph, link), icon(link.how)) {
                to = if let To::Screen(to) = link.to { Some(to) } else { None };
            }
        }
        if graph.goes_back(n) {
            row(ui, "flow-goes-back", "B  Back", "", "Goes back to the screen that opened it", Icon::Back);
        }
    }
    if band(ui, "flow-opened", "Opened by", &into.len().to_string()) {
        if into.is_empty() {
            feedback::explain(ui, Level::Warning, "No screen, press or moment is known to open it", ui.content_region_avail()[0]);
        }
        for (i, link) in &into {
            let from = &graph.screens[link.from].name;
            if row(ui, &format!("flow-opened-{i}"), from, &said(link), &told(&graph, link), icon(link.how)) {
                to = Some(link.from);
            }
        }
    }
    if let Some(front) = to.and_then(|n| graph.screens[n].front()) {
        cx.actions.push(Action::Menus(MenusAction::Pick(front)));
    }
}

thread_local! {
    /// The bands that are folded: they stay so from one screen to the next.
    static SHUT: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}

/// A band that stays as it was left. Whether it is open.
fn band(ui: &Ui, id: &'static str, words: &str, count: &str) -> bool {
    SHUT.with_borrow_mut(|shut| facts::band(ui, shut, id, words, count))
}

fn row(ui: &Ui, id: &str, words: &str, note: &str, does: &str, icon: Icon) -> bool {
    Row::new(id, words).icon(icon).note(note).does(does).list().show(ui).clicked
}
