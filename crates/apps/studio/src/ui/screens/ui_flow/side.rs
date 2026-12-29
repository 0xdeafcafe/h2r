//! What Properties says of the flow: the link that is picked, the ways
//! between two screens, and, of any screen, where it goes and what opens it.

use std::cell::RefCell;
use std::collections::BTreeSet;

use dear_imgui_rs::Ui;

use super::sheet::{said, told};
use super::{FlowView, Route, Pictures, Small};
use crate::ui::kit::card::Shot;
use crate::ui::kit::form::Property;
use crate::ui::kit::graph;
use crate::ui::kit::tips::{Bound, Tip};
use crate::app::Action;
use crate::app::menus::{MenusAction, WalkStep};
use crate::app::pieces::Front;
use crate::app::ui_flow::{Graph, How, To};
use crate::ui::kit::bar;
use crate::ui::kit::layout::{self, Area, Pad, Stick};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::screens::parts::facts::{self, counted};
use crate::ui::screens::parts::fact;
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
        To::Missing(_) => "Missing screen".to_owned(),
        To::Back => "Back".to_owned(),
        To::Stays => "Stays here".to_owned(),
        To::Unread => "Nobody has read it".to_owned(),
    }
}

impl FlowView {
    /// A link is picked, or two screens: Properties is the flow's.
    pub(crate) fn picked(&self) -> bool {
        self.source().is_some() || self.edge.is_some() || self.route.is_some()
    }

    pub(crate) fn properties(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut Pictures) {
        self.follow(cx.app);
        let (ui, room) = (cx.ui, cx.room);
        Area::here(ui, room).scroll(ui, "##menu-flow-side", |column| column.put(|_| {
            if self.route.is_some() {
                self.ways(cx);
                return;
            }
            if let Some(n) = self.source() {
                self.buttons(cx, n);
            }
            if let Some(link) = self.edge {
                self.link_facts(cx, link, pictures);
            }
        }));
        // Its list opens in the pane, and not in what scrolls.
        if let Some(link) = self.asked.take() {
            self.choose(ui, link);
        }
        self.list_here(cx);
    }

    fn buttons(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        let ui = cx.ui;
        let graph = self.graph.clone();
        let screen = &graph.screens[n];
        let exits = graph.buttons(n).filter(|(_, l)| l.to != To::Back).collect::<Vec<_>>();
        if band(ui, "flow-source", &screen.name, "") {
            let place = screen.front().map(|front| crate::app::menus::places::Place::of(&front).words().0);
            fact(ui, "flow-place", "Place", "Where the screen appears", place.unwrap_or(super::AREAS[screen.area].1));
            let opens: BTreeSet<_> = exits.iter().filter_map(|(_, l)| if let To::Screen(to) = l.to { Some(to) } else { None }).collect();
            fact(ui, "flow-exits", "Opens", "Different screens reached from this one", &counted(opens.len(), "screen"));
            let from: BTreeSet<_> = graph.openers(n).map(|(_, l)| graph.screens[l.from].name.as_str()).collect();
            if !from.is_empty() {
                let names = from.into_iter().collect::<Vec<_>>().join(", ");
                fact(ui, "flow-parents", "Opened by", &names, &names);
            }
        }
        let back = graph.goes_back(n);
        if !band(ui, "flow-buttons", "Buttons", &(exits.len() + usize::from(back)).to_string()) {
            return;
        }
        for (i, link) in exits {
            let id = format!("flow-goes-{i}");
            let does = told(&graph, link);
            let press = if link.press == "event" { "Automatic" } else { link.press.as_str() };
            let words = match press {
                "A" | "B" | "X" | "Y" => link.words.clone(),
                _ => format!("{press}  {}", link.words),
            };
            let button = Row::new(&id, &words).list().selected(self.edge == Some(i), cx.focused).does(&does);
            let button = match link.to {
                To::Screen(_) => button.trail(Icon::Forward, "Follow", "Go to the screen this button opens"),
                _ => button,
            };
            let hit = graph::press_row(ui, button, press);
            if hit.trail && let To::Screen(to) = link.to {
                self.pick(cx, to);
                return;
            } else if hit.clicked || hit.opened {
                self.pick_link(cx, i);
            }
        }
        if back {
            let row = Row::new("flow-goes-back", "Back").note("Previous screen").does("Returns to whichever screen opened this one");
            graph::press_row(ui, row, "B");
        }
    }

    fn link_facts(&mut self, cx: &mut Cx<'_, '_>, n: usize, pictures: &mut Pictures) {
        let ui = cx.ui;
        let graph = self.graph.clone();
        let link = &graph.links[n];
        if !band(ui, "flow-link", &link.words, "") {
            return;
        }
        let from = &graph.screens[link.from].name;
        fact(ui, "flow-from", "From", "The screen this button is on", from);
        let press = if link.press == "event" { "Automatic" } else { link.press.as_str() };
        let tip = Tip::new("Press", "The controller button or event that follows this link");
        Property { id: "flow-press", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
            graph::press_value(ui, w, press, &link.words);
        });
        if let Some(row) = &link.row && let Some(number) = row.strip_prefix("row.") {
            fact(ui, "flow-row", "Row", row, number.split(':').next().unwrap_or(number));
        }
        if let To::Screen(to) = link.to {
            let tip = Tip::new("Goes to", "The screen it opens");
            Property { id: "flow-to", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                if graph::destination_link(ui, w, &graph.screens[to].name) {
                    self.pick(cx, to);
                }
            });
        } else {
            fact(ui, "flow-to", "Goes to", "The screen it opens", &goal(&graph, &link.to));
        }
        let mut known = told(&graph, link);
        if !link.note.is_empty() && !link.at.is_empty() {
            known.push_str(&format!(". {}", link.note));
        }
        fact(ui, "flow-how", "Known", &known, link.how.words());
        if !link.at.is_empty() {
            fact(ui, "flow-read-at", "Read at", "The address, tag field or file that gives this link", &link.at);
        }
        let why = link.fixed();
        if button(ui, Button::new("flow-send-side", "Send it elsewhere\u{2026}", "Chooses the screen this button opens")
            .icon(Icon::Link).key(Bound::Focused("Return")).off(why.as_deref()))
        {
            self.asked = Some(n);
        }
        if let Some(was) = link.was
            && button(ui, Button::new("flow-reset-side", "Send it where the game does", "Takes it out of the package").icon(Icon::Back))
        {
            self.send(cx, n, was.to_owned());
        }
        if let To::Screen(to) = link.to {
            let off = cx.app.flow_open_off(&graph.screens[to]);
            layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |column| column.put(|_| {
                bar::action_group_spaced(ui, space::WORD, |row| {
                    if row.show(Button::new("flow-follow-side", "Go where it goes", "Picks the screen it opens").icon(Icon::Forward)) {
                        self.pick(cx, to);
                    }
                    if row.show(Button::new("flow-in-game-side", "Open in game", "Opens the screen on the main menu of the game that runs, as its file is here").icon(Icon::Play).off(off.as_deref())) {
                        cx.actions.push(Action::Menus(MenusAction::InGame(graph.screens[to].id.clone())));
                    }
                });
            })));
            if let Some(front) = graph.screens[to].front()
                && band(ui, "flow-target", "Destination", "")
            {
                let (picture, nothing) = match pictures.get(cx, &front) {
                    Small::Ready(texture, pixels) => (Some((texture, pixels)), ""),
                    Small::Coming => (None, "Drawing the screen"),
                    Small::Failed(_) => (None, "Preview unavailable"),
                };
                let tip = Tip::new(&graph.screens[to].name, "Follow this button to its destination").key(Bound::Focused("Return"));
                let shot = Shot { id: "flow-destination", tip: tip.note(nothing), picture, note: "", icon: Icon::Picture, off: None };
                layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |column| {
                    let width = column.width().min(size::MENU_DESTINATION);
                    let height = (width * 0.75).round();
                    column.band(height, |row| {
                        row.stick(Stick::Top, [width, height]).draw(ui, |area| {
                            if shot.alone(ui, area.size()).clicked {
                                self.pick(cx, to);
                            }
                        });
                    });
                }));
            }
        }
        if link.site.is_some() && graph.screens[link.from].tag.is_some() {
            let package = cx.app.package_name(&cx.app.write_target_name());
            Row::new("flow-package", &package).icon(Icon::Package).note("Applies next game")
                .does("The game reads the saved route when it next starts").says(ui);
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
            Row::new("flow-goes-back", "B  Back").icon(Icon::Back).does("Goes back to the screen that opened it").list().says(ui);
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
