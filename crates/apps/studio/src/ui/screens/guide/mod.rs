//! The guide (docs/apps/studio/design/guide.md), on one of its pages: the
//! list of them at the left ([`tree`]), and beside it Getting started
//! ([`begin`]), with the first steps and what can be made, or a page that
//! says how something is done ([`page`]). At the right of Getting started
//! is what a try of the picked thing opens ([`opens`]).
//!
//! The pages' words are `app::guide`'s, and what a try does is
//! `app::practice`'s. The browser has the same pages; there a try is on the
//! level that is open.

mod begin;
mod first;
mod illustration;
mod opens;
mod page;
#[cfg(all(test, feature = "native"))]
mod tests;
mod tools;
mod tree;

use dear_imgui_rs::{Key, PopupQueryFlags};

use crate::app::App;
use crate::app::guide::{self, Shelf, TOPICS, Topic};
use crate::app::shell::{LinkPage, Page};
use crate::ui::guide::show;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen, Status};
#[cfg(feature = "native")]
use crate::{app::Action, app::practice::PracticeAct, ui::shell::Cell};

const PAGES: &str = "guide-pages";
const OUTLINE: &str = "guide-outline";
const OPENS: &str = "guide-opens";
#[cfg(feature = "native")]
const PUT_BACK: &str = "guide-put-back";

pub(super) struct Guide {
    fit: bool,
    /// What of the page is scrolled to when it is next drawn: a card of
    /// Getting started, or a section of a page with a text of its own.
    jump: Option<usize>,
    /// The numbered part picked by a Sound step.
    sound_mark: Option<usize>,
    find: String,
    /// The words last looked for, and the pages that have them.
    found: (String, Vec<&'static str>),
    /// The folders of the list that are shut.
    shut: Vec<Shelf>,
    /// The page shown, and the address it was asked by.
    page: &'static str,
    asked: Option<String>,
    /// What is picked on Getting started, by its place in [`TOPICS`], and
    /// how many of them stand side by side.
    picked: usize,
    across: usize,
    /// The sections of the right pane that are open.
    open: [bool; 4],
}

impl Default for Guide {
    fn default() -> Self {
        Self { fit: false, jump: None, sound_mark: None, find: String::new(), found: Default::default(), shut: Vec::new(), page: guide::START, asked: None, picked: 0, across: 5, open: [true; 4] }
    }
}

/// Open the editor `topic` is made in, on something to try it on.
fn attempt(cx: &mut Cx<'_, '_>, topic: &Topic) {
    #[cfg(feature = "native")]
    cx.actions.push(Action::TryIt { id: topic.id.to_owned(), landed: false });
    #[cfg(not(feature = "native"))]
    if let Err(why) = cx.app.try_it(topic.id) {
        cx.app.error(why);
    }
}

/// What a try of `topic` opens and what it needs, in a line.
fn tries(topic: &Topic) -> String {
    let what = match topic.level {
        "" => topic.opens.first().map_or(topic.name, |o| o.name),
        level => level,
    };
    if cfg!(feature = "native") {
        let disc = if topic.level.is_empty() { "" } else { "Your Halo 2 disc" };
        let needs: Vec<&str> = [disc, topic.needs].into_iter().filter(|n| !n.is_empty()).collect();
        let needs = if needs.is_empty() { String::new() } else { format!(". Needs: {}", needs.join(". ")) };
        format!("Opens the real editor on {what}. What you save goes to the package Practice{needs}")
    } else {
        "Opens the real editor on the level that is open".to_owned()
    }
}

/// The topic made in the editor `page` is about, or that `page` is of.
fn topic_on(page: &str) -> Option<&'static Topic> {
    guide::topic_of(page).or_else(|| TOPICS.iter().find(|t| t.editor == page))
}

impl Guide {
    /// The page the window's link is on, and what it picks there.
    fn settle(&mut self, app: &mut App) {
        let page = app.guide_page();
        app.frame.guide = page;
        if self.page != page {
            self.sound_mark = None;
        }
        self.page = page;
        let address = app.frame.chain.current().map(|l| l.address.clone());
        let asked = address.as_ref().map(ToString::to_string);
        if asked != self.asked {
            let topic = address.as_ref().and_then(guide::at).and_then(|(_, topic)| topic);
            if let Some(n) = topic.and_then(|topic| TOPICS.iter().position(|t| t.id == topic.id)) {
                self.picked = n;
            }
            if let Some(n) = address.as_ref().and_then(guide::section_at) {
                self.jump = Some(n);
            }
            self.asked = asked;
        }
    }

    fn topic(&self) -> &'static Topic {
        &TOPICS[self.picked]
    }

    /// The page's own keys (`app::shortcuts`, "Guide").
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        let over = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        if over || !cx.focused || keys::steering() || io.want_text_input() || ui.is_any_item_active() {
            return;
        }
        if io.key_super() || io.key_ctrl() || io.key_alt() || io.key_shift() {
            return;
        }
        let once = |key| ui.is_key_pressed_with_repeat(key, false);
        if crate::ui::interact::page_escape(ui) {
            if let Err(why) = cx.app.open_page(LinkPage::Home.key()) {
                cx.app.error(why);
            }
            return;
        }
        if once(Key::C) { self.copy(cx); }
        if once(Key::F) { self.fit = !self.fit; }
        let begins = self.page == guide::START;
        if once(Key::Enter) || once(Key::KeypadEnter) {
            let topic = if begins { Some(self.topic()) } else { topic_on(self.page) };
            if let Some(topic) = topic {
                match cx.app.try_off(topic) {
                    Some(why) => cx.app.info(why),
                    None => attempt(cx, topic),
                }
            }
        }
        if !begins {
            return;
        }
        if once(Key::Space) {
            show(cx.app, self.topic().page);
        }
        for (key, forward, by) in [(Key::LeftArrow, false, 1), (Key::RightArrow, true, 1), (Key::UpArrow, false, self.across), (Key::DownArrow, true, self.across)] {
            if ui.is_key_pressed(key) {
                self.picked = step(self.picked, forward, by);
                if !self.fit { cx.show_pane(OPENS); }
            }
        }
    }
}

/// The card `by` places on from the `n`th, or back, where there is one.
fn step(n: usize, forward: bool, by: usize) -> usize {
    let to = if forward { n + by } else { n.checked_sub(by).unwrap_or(n) };
    if to < TOPICS.len() { to } else { n }
}

impl Screen for Guide {
    fn id(&self) -> &'static str {
        "guide"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Guide)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if self.fit { return Vec::new(); }
        let mut all = vec![Pane::new(PAGES, "Guide", Icon::Help, Place::Left)];
        if app.guide_page() == guide::START {
            all.push(Pane::new(OPENS, "What it opens", Icon::Open, Place::Right));
            all.push(Pane::new(OUTLINE, "On this page", Icon::List, Place::Right));
        }
        all
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        if id != OPENS {
            return None;
        }
        let addressed = app.frame.chain.current()
            .filter(|link| self.asked.as_deref() != Some(link.address.to_string().as_str()))
            .and_then(|link| guide::at(&link.address))
            .and_then(|(_, topic)| topic);
        Some(addressed.unwrap_or_else(|| self.topic()).name.to_owned())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.settle(cx.app);
        match id {
            PAGES => self.tree(cx),
            OUTLINE => self.outline(cx),
            _ => self.opens(cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.toolbar(cx);
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        self.settle(cx.app);
        self.keys(cx);
        if self.page == guide::START { self.begin(cx) } else { self.read(cx) }
    }

    #[cfg(feature = "native")]
    fn status(&self, app: &App) -> Status {
        let practice = app.practice();
        let page = app.guide_page();
        let hint = match page {
            _ if practice.saves => "What you save goes to Practice now. Your own packages are not touched.",
            guide::START | "sound" => "Try it opens a copy in Practice. Your own packages are not touched.",
            _ => "Escape goes back to Home.",
        };
        let cells = practice.before.then(|| Cell {
            id: PUT_BACK,
            words: "Put Practice back".to_owned(),
            does: "Brings back the Practice package that was thrown away or begun again",
            acts: true,
        });
        let source = app.source().map(|s| s.path()).or_else(|| app.halo1_source().map(|s| s.path()))
            .or_else(|| app.content().map(|found| found.folder.as_path()))
            .map(|path| Cell {
                id: "guide-source",
                words: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
                does: "The disc or folder the levels come from",
                acts: false,
            });
        Status { hint: hint.to_owned(), cells: cells.into_iter().chain(source).collect() }
    }

    #[cfg(not(feature = "native"))]
    fn status(&self, app: &App) -> Status {
        let hint = match app.guide_page() {
            guide::START => "Try it opens the real editor on the level that is open. Cmd+S keeps what you did in a package in this browser.",
            _ => "Escape goes back to Home.",
        };
        Status { hint: hint.to_owned(), cells: Vec::new() }
    }

    #[cfg(feature = "native")]
    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == PUT_BACK {
            cx.actions.push(Action::Practice(PracticeAct::Back));
        }
    }
}
