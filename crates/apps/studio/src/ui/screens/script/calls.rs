//! Navigation over the level's script references. Keep the two directions
//! in the same order as Properties, but keep a separate port for every
//! occurrence. The source of a wake is the caller, on either side.
use hs::Item;

use super::list::icon;
use crate::app::scripts::{Entry, Link, LinkKind, Loaded, Target, nav};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::call_map::{Branch, Hit, View};
use crate::ui::kit::{feedback, icon::Icon, layout::Area};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Calls {
    view: View,
    read: Option<(u64, u64, nav::Key)>,
    incoming: usize,
    edges: Vec<Edge>,
}

struct Edge {
    peer: Item,
    name: String,
    from: nav::Key,
    to: nav::Key,
    source: Item,
    start: usize,
    end: usize,
    line: usize,
}

/// A wake has one script argument. Keep the whole expression together,
/// including whitespace, but never expand a general reference past its
/// token without knowing the form of its enclosing expression.
fn source_range(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    text.get(start..end)?;
    let before = text[..start].trim_end();
    let after = text[end..].trim_start();
    if let Some(head) = before.strip_suffix("wake")
        && before.len() < start
        && let Some(prefix) = head.trim_end().strip_suffix('(')
        && after.starts_with(')')
    {
        return Some((prefix.len(), text.len() - after.len() + 1));
    }
    Some((start, end))
}

impl Edge {
    fn new(map: &str, peer: &Entry, source: &Entry, link: &Link) -> Option<Self> {
        let text = &source.source.source;
        let (start, end) = source_range(text, link.start, link.end)?;
        Some(Self {
            peer: peer.source.item,
            name: peer.source.name.clone(),
            from: nav::Key::of(map, source),
            to: nav::Key::of(map, peer),
            source: source.source.item,
            start,
            end,
            line: 1 + text[..start].matches('\n').count(),
        })
    }

    fn branch(&self, drafts: &nav::Drafts) -> Branch<'_> {
        Branch {
            name: &self.name,
            icon: icon(self.peer),
            line: self.line,
            source: &self.from.name,
            changed: drafts.get(&self.to).is_some_and(nav::Draft::changed),
            stale: drafts.get(&self.from).is_some_and(nav::Draft::changed),
        }
    }

    fn occurrence(&self) -> ScriptAction {
        ScriptAction::SelectRange { item: self.source, first: self.start, last: self.end }
    }
}

impl Calls {
    fn read(&mut self, l: &Loaded, e: &Entry) {
        self.edges.clear();
        let kind = match e.source.item {
            Item::Script(_) => LinkKind::Script,
            Item::Global(_) => LinkKind::Global,
        };
        for (item, _, _) in l.uses(kind, &e.source.name) {
            // A recursive call already has a port among the outgoing calls.
            if item == e.source.item { continue; }
            let Some(caller) = l.entry(item) else { continue };
            for link in &caller.links {
                if link.kind == kind && l.resolve(link, None) == Ok(Target::Item(e.source.item)) {
                    self.edges.extend(Edge::new(&l.map, caller, caller, link));
                }
            }
        }
        self.incoming = self.edges.len();
        for link in &e.links {
            if matches!(link.kind, LinkKind::Script | LinkKind::Global)
                && let Ok(Target::Item(item)) = l.resolve(link, None)
                && let Some(target) = l.entry(item)
            {
                self.edges.extend(Edge::new(&l.map, target, e, link));
            }
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let app = &*cx.app;
        let Ok(l) = app.scripts_loaded() else { return };
        let Some(e) = app.scripts.selected.and_then(|item| l.entry(item)) else { return };
        let now = (app.session.world_rev(), app.scripts.compiles, nav::Key::of(&l.map, e));
        let reset = self.read.as_ref() != Some(&now);
        if reset {
            self.read(l, e);
            self.read = Some(now);
        }
        if self.edges.is_empty() {
            feedback::empty(cx.ui, "script-no-calls", Icon::Script, "No linked scripts or globals", "Properties lists other level references", None, cx.room);
            return;
        }
        let drafts = app.scripts.drafts.borrow();
        let rows: Vec<_> = self.edges.iter().map(|edge| edge.branch(&drafts)).collect();
        let hit = Area::here(cx.ui, cx.room).draw(cx.ui, |area| self.view.show(cx.ui, area.size(), &e.source.name, self.incoming, &rows, reset)).flatten();
        let target = match hit {
            Some(Hit::Definition(i)) => Some(ScriptAction::Select(self.edges[i].peer)),
            // Docked panes draw before the editor, which drops a clean
            // draft of any definition still in the background. Move the
            // caret when the selection action runs after both have drawn.
            Some(Hit::Occurrence(i)) => Some(self.edges[i].occurrence()),
            None => None,
        };
        if let Some(action) = target {
            cx.actions.push(Action::Script(action));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::app::map_cards_tests::Temp;
    use crate::app::scripts::tests::scripted_source;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button, Step};

    #[test]
    fn repeated_wakes_select_only_the_exact_expression() {
        let source = "(wake e1_main)\n  (wake  e1_main )";
        let at = source.rfind("e1_main").unwrap();
        let (a, b) = source_range(source, at, at + "e1_main".len()).unwrap();
        assert_eq!(&source[a..b], "(wake  e1_main )");
        assert_eq!(source_range(source, at, usize::MAX), None);
    }

    #[test]
    fn definitions_and_line_ports_use_different_destinations_and_keep_back() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let t = Temp::new("script-call-map");
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(scripted_source(&t.0, true)));
        app.open_page("scripts").unwrap();
        h.frames(&mut app, 4).unwrap();
        app.dispatch(Action::Script(ScriptAction::Select(Item::Script(0))));
        h.frames(&mut app, 3).unwrap();
        let press = |h: &mut Headless, app: &mut App, part: &str| {
            h.step(app, &Step::Click(part.into(), Button::Left)).unwrap();
            h.frames(app, 3).unwrap();
        };
        // The foot shows its problems first.
        press(&mut h, &mut app, "pane-scripts-problems>Calls");
        press(&mut h, &mut app, "pane-scripts-calls>###script-call-line-0");
        assert_eq!(app.scripts.selected, Some(Item::Script(1)));
        assert!(h.scene.find("screen-scripts>##script-text-false-main").is_ok());
        let (key, end, peer) = {
            let l = app.scripts_loaded().unwrap();
            let e = l.entry(Item::Script(1)).unwrap();
            let mut calls = Calls::default();
            calls.read(l, e);
            let peer = calls.edges.iter().position(|p| p.name == "helper").unwrap();
            let edge = &calls.edges[peer];
            assert_eq!(&e.source.source[edge.start..edge.end], "helper");
            (edge.from.clone(), edge.end, peer)
        };
        assert_eq!(app.scripts.drafts.borrow()[&key].caret.at, end);
        press(&mut h, &mut app, &format!("pane-scripts-calls>###script-call-name-{peer}"));
        assert_eq!(app.scripts.selected, Some(Item::Script(0)));
        assert!(h.scene.find("screen-scripts>##script-text-false-helper").is_ok());
        press(&mut h, &mut app, "tools-scripts>##script-actions");
        press(&mut h, &mut app, "##script-back");
        assert_eq!(app.scripts.selected, Some(Item::Script(1)));
    }

    #[test]
    fn line_links_never_apply_map_offsets_to_a_different_draft() {
        let t = Temp::new("script-call-map-draft");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(scripted_source(&t.0, true)));
        app.sync_scripts();
        let l = app.scripts_loaded().unwrap();
        let mut calls = Calls::default();
        calls.read(l, l.entry(Item::Script(0)).unwrap());
        let edge = &calls.edges[0];
        let mut draft = nav::Draft::new(&l.entry(edge.source).unwrap().source.source);
        draft.replace("(script dormant main none)");
        app.scripts.drafts.borrow_mut().insert(edge.from.clone(), draft);
        assert!(edge.branch(&app.scripts.drafts.borrow()).stale);
        let before = app.scripts.selected;
        app.dispatch(Action::Script(edge.occurrence()));
        assert_eq!(app.scripts.selected, before);
        assert!(app.scripts.drafts.borrow()[&edge.from].caret.edit.is_none());
    }
}
