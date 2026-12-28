//! New: a script or a global with nothing in it yet, by its name and what
//! starts it.

use crate::app::scripts::nav::{self, GLOBAL};
use crate::app::{Action, ScriptAction};
use crate::ui::kit::field::Combo;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

use super::side::kind_words;

const ID: &str = "New script###script-new-dialog";
/// What New starts on: a script the level runs by itself.
const FIRST: &str = "startup";

#[derive(Default)]
pub(super) struct New {
    want: bool,
    name: String,
    kind: String,
}

/// What a kind is called in the list.
fn words(kind: &str) -> String {
    if kind == GLOBAL { "Global".to_owned() } else { format!("Script, {}", kind.replace('_', " ")) }
}

impl New {
    pub(super) fn open(&mut self) {
        *self = Self { want: true, name: String::new(), kind: FIRST.to_owned() };
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Self { want, name, kind } = self;
        if !*want {
            return;
        }
        let Ok(l) = cx.app.scripts_loaded() else {
            *want = false;
            return;
        };
        let full = (!cx.app.session.allow_growth()).then_some("A new one makes a full table grow: turn on Edit > Allow growing full blocks first");
        let actions = &mut *cx.actions;
        crate::ui::kit::dialog::Dialog::new(ID).lead("Add a script or global to this scenario.").show(ui, want, |d| {
            d.body(|| {
                let problem = nav::name_refusal(l, kind.as_str() == GLOBAL, name.trim());
                d.input("Name", "script-new-name", Tip::new("Name", "What other scripts call it by"), "door_opens", name, problem);
                let kinds: Vec<&str> = l.catalog.script_kinds().iter().map(String::as_str).chain([GLOBAL]).collect();
                let all: Vec<String> = kinds.iter().map(|k| words(k)).collect();
                let shown: Vec<&str> = all.iter().map(String::as_str).collect();
                let on = kinds.iter().position(|k| *k == kind.as_str()).unwrap_or(0);
                let tip = Tip::new("What it is", "A global holds a value. The kind of a script says when it runs");
                if let Some(n) = d.form("What it is", |w| Combo::new("script-new-kind", tip, shown[on], w).choose(ui, &shown, on)) {
                    kinds[n].clone_into(kind);
                }
                crate::ui::kit::words::note(ui, kind_words(kind), None);
                if let Some(why) = full {
                    d.error(why);
                }
            });
            let named = name.trim();
            let off = nav::name_refusal(l, kind.as_str() == GLOBAL, named).or(full);
            match d.action("script-new", "Create", false, off) {
                Some(true) => {
                    actions.push(Action::Script(ScriptAction::Add { source: nav::starter(l, kind, named) }));
                    true
                }
                Some(false) => true,
                None => false,
            }
        });
    }
}
