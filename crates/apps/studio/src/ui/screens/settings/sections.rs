//! The index and the scrolling form share the same anchors. Measure them
//! as the controls draw, so wrapping, folding and newly added tools all count.

use dear_imgui_rs::Ui;

use crate::ui::interact::{self, Panel};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{feedback, field};
use crate::ui::shell::Cx;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Part {
    #[default]
    General,
    Appearance,
    Assistant,
    Connections,
    Skills,
    Tools,
    Spark,
    Pictures,
    Larger,
    Cost,
    Notices,
    Keys,
}

use Part::*;

const ALL: [Part; 12] = [General, Appearance, Assistant, Connections, Skills, Tools, Spark, Pictures, Larger, Cost, Notices, Keys];

impl Part {
    fn item(self) -> (&'static str, &'static str, &'static str) {
        match self {
            General => ("general", "General", "Restart when built, get things ready in the background"),
            Appearance => ("appearance", "Appearance", "Theme, dark, light, as the computer is set, reduce motion"),
            Assistant => ("assistant", "Assistant", "Work in a copy or edit the draft, OpenAI spending, cost, most a month"),
            Connections => ("connections", "Connections", "Who answers: Claude, Codex or Ollama"),
            Skills => ("skills", "Skills", "Add from a folder or link"),
            Tools => ("servers", "Tools from other programs", "Add a server or test it"),
            Spark => ("spark", "Guilty Spark", "Answers from the guide or an AI, hints, how often, pointing, all hints"),
            Pictures => ("pictures", "Pictures", "Use the local pack"),
            Larger => ("larger", "Larger pictures", "Upscale, size, sharpen and kinds of picture"),
            Cost => ("cost", "Space and memory", "Disk space, time, progress and queue"),
            Notices => ("notices", "Notifications", "Allow notifications when a job ends"),
            Keys => ("keys", "Keyboard shortcuts", "Open the keyboard and change a key"),
        }
    }

    fn parent(self) -> Option<Part> {
        match self {
            Connections | Skills | Tools | Spark => Some(Assistant),
            Larger | Cost => Some(Pictures),
            _ => None,
        }
    }

    fn matches(self, query: &str) -> bool {
        let (_, name, words) = self.item();
        [name, words].iter().any(|text| text.to_lowercase().contains(query))
    }
}

#[derive(Default)]
pub(super) struct Sections {
    find: String,
    folded: Vec<Part>,
    selected: Part,
    focused: Option<Part>,
    to: Option<Part>,
    at_top: Part,
    last_y: Option<f32>,
    jumping: bool,
}

impl Sections {
    pub(super) fn selected(&self) -> Part {
        self.selected
    }

    pub(super) fn hint(&self) -> &'static str {
        match self.selected {
            Pictures | Larger | Cost => "Changing the size updates the estimate. A running job keeps its own settings.",
            Skills | Tools => "More options are at the end of each row.",
            Notices => "These switches apply to every window.",
            _ => "Select a section or search for a setting.",
        }
    }

    pub(super) fn go(&mut self, to: Part) {
        self.selected = to;
        self.to = Some(to);
        self.folded.retain(|p| Some(*p) != to.parent());
    }

    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::find_here(ui, Panel::Page);
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.search(|search| {
            let tip = Tip::new("Search settings", "Searches section names and the settings in them");
            field::search(ui, "settings-find", tip, "Search settings", &mut self.find, search.width());
        });
        dock.fill(|list| self.list(cx, list));
    }

    fn list(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let query = self.find.trim().to_lowercase();
        // A named scroll sets the same section highlight as the page's own jump.
        let selected = ALL.into_iter().find(|part| {
            let (id, _, _) = part.item();
            crate::paint_probe::pose::scrolling_to("settings-", id)
        }).unwrap_or(self.selected);
        let desktop = cx.app.upscale.desktop();
        let available = |part: Part| desktop || part.parent().is_none();
        let found = |part: Part| available(part) && (part.matches(&query) || part.parent().is_some_and(|p| p.matches(&query)));
        let room = area.size();
        if !ALL.into_iter().any(found) {
            if feedback::empty(ui, "settings-none", Icon::Search, "No matching setting", "", Some(("Show all", "Clears the search")), room) {
                self.find.clear();
            }
            return;
        }
        let mut focused = None;
        area.scroll(ui, "##settings-list", |column| {
            column.space(space::GROUP);
            for part in ALL {
                let children = || ALL.into_iter().filter(|p| p.parent() == Some(part) && available(*p));
                if !found(part) && !children().any(found) {
                    continue;
                }
                let parent = part.parent();
                if query.is_empty() && parent.is_some_and(|p| self.folded.contains(&p)) {
                    continue;
                }
                let (id, name, about) = part.item();
                let branch = children().next().is_some();
                let fold = (query.is_empty() && parent.is_none()).then(|| branch && !self.folded.contains(&part));
                let picked = selected == part || (fold == Some(false) && selected.parent() == Some(part));
                let key = format!("settings-section-{id}");
                let row = Row::new(&key, name)
                    .tree(usize::from(parent.is_some()), fold)
                    .does(about)
                    .selected(picked, true);
                let hit = column.put(|_| match part {
                    General => row.icon(Icon::Settings),
                    Appearance => row.icon(Icon::Show),
                    Assistant => row.icon(Icon::Chat),
                    Pictures => row.icon(Icon::Picture),
                    Notices => row.icon(Icon::Info),
                    Keys => row.icon(Icon::Key),
                    _ => row,
                }.show(ui));
                if hit.at.focused {
                    focused = Some(part);
                }
                if let Some(open) = hit.fold.filter(|_| branch) {
                    self.folded.retain(|p| *p != part);
                    if !open {
                        self.folded.push(part);
                    }
                } else if hit.clicked || hit.opened || hit.fold.is_some() {
                    if part == Keys {
                        if let Err(why) = cx.app.open_page("shortcuts") {
                            cx.app.error(why);
                        }
                    } else {
                        self.go(part);
                    }
                } else if hit.at.focused && self.focused != focused && part != Keys && self.focused.is_some() {
                    self.go(part);
                }
            }
        });
        self.focused = focused;
    }

    /// The caller opens the section when a jump lands in it.
    pub(super) fn mark(&mut self, ui: &Ui, part: Part) -> bool {
        // A field needs room above it for the form's pinned heading.
        let inset = match part {
            Connections | Larger | Cost => size::BLOCK,
            _ => 0.0,
        };
        let (mark, _) = Area::here(ui, [0.0, 0.0]).corners();
        let y = mark[1] - ui.window_pos()[1] - inset;
        if part == General || y <= 1.0 {
            self.at_top = part;
        }
        if self.to == Some(part) {
            ui.set_scroll_y((ui.scroll_y() + y).max(0.0));
            self.to = None;
            self.jumping = true;
            return true;
        }
        self.to.and_then(Part::parent) == Some(part)
    }

    pub(super) fn finish(&mut self, ui: &Ui) {
        if std::mem::take(&mut self.jumping) {
            self.last_y = None;
            return;
        }
        let y = ui.scroll_y();
        if self.last_y.is_some_and(|old| old != y) && self.to.is_none() {
            self.selected = if y > 0.0 && y >= ui.scroll_max_y() - 1.0 { Notices } else { self.at_top };
        }
        self.last_y = Some(y);
    }
}
