//! What the script or global shown is, at the right: when it runs, what
//! its text names and what names it.

use dear_imgui_rs::Ui;
use hs::Item;

use super::list::icon;
use crate::app::scripts::nav;
use crate::app::scripts::{Entry, LinkKind, Loaded};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::{self as icons, Icon};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::{Words, paragraph};
use crate::ui::screens::parts::{fact, opens, words_in};
use crate::ui::shell::Cx;

pub(super) struct About {
    facts: bool,
    refers: bool,
    used: bool,
}

impl Default for About {
    fn default() -> Self {
        Self { facts: true, refers: true, used: true }
    }
}

/// What a script of `kind` does by itself, or a global is.
pub(super) fn kind_words(kind: &str) -> &'static str {
    match kind {
        nav::GLOBAL => "A value every script can read and change",
        "startup" => "Runs once, when the level starts",
        "dormant" => "Waits until another script wakes it, then runs once",
        "continuous" => "Runs from its start again each time it ends",
        "static" => "Runs when another script calls it, and can answer a value",
        "stub" => "Stands for a script of the same name that takes its place",
        "command_script" => "Orders for a character: it runs on the ones it is given to",
        _ => "A script",
    }
}

fn link_icon(kind: LinkKind) -> Icon {
    match kind {
        LinkKind::Script => Icon::Script,
        LinkKind::Global => Icon::Label,
        LinkKind::Object => Icon::Crate,
        LinkKind::Volume => Icon::Volume,
        LinkKind::Tag => Icon::Link,
    }
}

/// Its name, and what it does.
fn head(ui: &Ui, cx: &Cx<'_, '_>, e: &Entry) {
    layout::column(ui, |col| {
        col.inset(Pad::all(space::EDGE), |col| {
            col.put(|w| layout::across(ui, [w, size::ROW], &[Len::Is(size::ICON), Len::REST], space::ICON, |n, cell| {
                if n == 0 {
                    let at = cell.stick(Stick::Centre, [size::ICON; 2]).corners().0;
                    icons::draw(ui, icon(e.source.item), at);
                } else {
                    let words = crate::ui::kit::words::fit(ui, &e.source.name, cell.width());
                    Words::Strong.show(ui, &cx.studio.fonts(), &words);
                }
            }));
            col.put(|w| paragraph(ui, kind_words(&e.kind), t::LABEL, w));
        });
    });
}

/// `×3`, or nothing for once.
fn times(n: usize) -> String {
    if n > 1 { format!("\u{d7}{n}") } else { String::new() }
}

impl About {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let app = &*cx.app;
        let Ok(l) = app.scripts_loaded() else { return };
        let Some(e) = app.scripts.selected.and_then(|i| l.entry(i)) else {
            feedback::empty(ui, "script-about-none", Icon::Script, "No script is shown", "Pick one to see what it uses", None, room);
            return;
        };
        let mut go = None;
        Area::here(ui, room).scroll(ui, "##script-about", |col| col.put(|_| {
            head(ui, cx, e);
            if opens(ui, "script-facts", if e.kind == nav::GLOBAL { "Global" } else { "Script" }, "", &mut self.facts) {
                if e.kind == nav::GLOBAL {
                    fact(ui, "script-type", "Type", "What it can hold", &e.type_name);
                } else {
                    fact(ui, "script-kind", "Kind", kind_words(&e.kind), &e.kind);
                    fact(ui, "script-type", "Answers", "The type of the value it gives to the script that calls it", &e.type_name);
                }
                fact(ui, "script-nodes", "Nodes", "The room it takes in the level: a node for each name and value", &e.nodes.to_string());
                fact(ui, "script-free", "Nodes free", "The room left for scripts. A script takes a node for each name and value in it",
                    &crate::ui::kit::words::thousands(l.free_nodes()));
                if let Some(changed) = super::shown(app, |_, _, d| d.changed()) {
                    let source = if changed { "Not in the level yet" } else { "As the level has it" };
                    fact(ui, "script-draft", "Source", "Read out of the level: comments, layout and the source's file name are not in it", source);
                }
            }
            let refers = self.refers_to(ui, cx, l, e);
            go = self.used_by(ui, l, e).or(refers);
        }));
        cx.actions.extend(go.map(Action::Script));
    }

    /// What its text names, scripts and globals first.
    fn refers_to(&mut self, ui: &Ui, cx: &Cx<'_, '_>, l: &Loaded, e: &Entry) -> Option<ScriptAction> {
        let refs = nav::references(&e.links);
        if !opens(ui, "script-refers", "Refers to", &refs.len().to_string(), &mut self.refers) {
            return None;
        }
        if refs.is_empty() {
            words_in(ui, "Nothing of the level's");
        }
        let mut go = None;
        for r in refs {
            let to = e.links.get(r.link).map(|k| l.resolve(k, cx.app.session.scenario()));
            let why = to.and_then(Result::err);
            let does = match (&why, r.kind) {
                (Some(why), _) => format!("It goes nowhere: {why}"),
                (None, LinkKind::Script | LinkKind::Global) => "Shows its text".to_owned(),
                (None, LinkKind::Object | LinkKind::Volume) => "Selects it in the level".to_owned(),
                (None, LinkKind::Tag) => "Opens the tag".to_owned(),
            };
            let note = [r.kind.name(), &times(r.count)].join(" ");
            let id = format!("script-ref-{}", r.link);
            let icon = if why.is_some() { Icon::Warning } else { link_icon(r.kind) };
            if Row::new(&id, &r.name).list().icon(icon).note(note.trim_end()).dim(why.is_some()).does(&does).show(ui).clicked {
                go = Some(ScriptAction::Follow { item: e.source.item, link: r.link });
            }
        }
        go
    }

    /// The scripts and globals whose text names it.
    fn used_by(&mut self, ui: &Ui, l: &Loaded, e: &Entry) -> Option<ScriptAction> {
        let kind = if matches!(e.source.item, Item::Script(_)) { LinkKind::Script } else { LinkKind::Global };
        let users = l.uses(kind, &e.source.name);
        if !opens(ui, "script-used", "Used by", &users.len().to_string(), &mut self.used) {
            return None;
        }
        if users.is_empty() {
            words_in(ui, "No other script names it");
        }
        let mut go = None;
        for (item, name, n) in users {
            let id = format!("script-use-{item:?}");
            if Row::new(&id, name).list().icon(icon(item)).note(&times(n)).does("Shows its text").show(ui).clicked {
                go = Some(ScriptAction::Select(item));
            }
        }
        go
    }
}
