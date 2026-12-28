//! Renaming the thing under the cursor where it stands in the text: the
//! level's thing, a script or a global, and every use of its name in the
//! scripts, in one step to undo (docs/apps/studio/design/scripts.md, "Renaming").

use hs::Item;
use scenario_edit::{NameKind, encounters::ScriptUses};
use script_names::Target;

use super::text::Under;
use crate::app::App;
use crate::app::script_many::Reach;
use crate::ui::kit::field::{TextField, note, returned};
use crate::ui::kit::layout;
use crate::ui::kit::menu;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const POPUP: &str = "##script-rename";

#[derive(Clone, Copy, PartialEq)]
enum Thing {
    /// Of the level.
    Level(NameKind, usize),
    /// A script or a global.
    Definition(Item),
}

struct On {
    thing: Thing,
    was: String,
    name: String,
    at: [f32; 2],
    asked: bool,
    /// The name last looked at, and how many uses change with it.
    takes: Option<(String, Result<Reach, String>)>,
}

#[derive(Default)]
pub(super) struct Rename {
    on: Option<On>,
}

/// The kind and place in the level of what `under` names.
fn target(under: &Under) -> Result<Thing, &'static str> {
    let Some(name) = &under.name else {
        return Err("Put the cursor on the name of a script, a global, a squad or a trigger volume to rename it");
    };
    match name.target.as_ref() {
        Some(Target::Level { block, indices }) => {
            let kind = match block.as_str() {
                "trigger_volumes" => NameKind::Volume,
                "squads" => NameKind::Squad,
                _ => return Err("Only a squad and a trigger volume take their uses in the scripts with them. Others are renamed on the level's page"),
            };
            indices.first().map(|n| Thing::Level(kind, *n)).ok_or("The level has nothing by that name")
        }
        _ => Err("That is not a thing of this level, so it keeps its name"),
    }
}

fn says(thing: Thing) -> &'static str {
    match thing {
        Thing::Definition(Item::Script(_)) => "script",
        Thing::Definition(Item::Global(_)) => "global",
        Thing::Level(NameKind::Squad, _) => "squad",
        Thing::Level(..) => "volume",
    }
}

/// What a rename of a `thing` changes with it.
fn renames(thing: &str, reach: Reach) -> String {
    let level = reach.level.words();
    let uses = match reach {
        Reach { places: 0, .. } if level.is_empty() => return format!("Renames the {thing}. Nothing uses it"),
        Reach { places: 0, .. } => String::new(),
        Reach { scripts: 0, places, .. } => format!(" and its {places} uses in the scripts"),
        _ => format!(" and its {}", reach.words()),
    };
    let level = if level.is_empty() { level } else { format!(", and changes {level} in the level") };
    format!("Renames the {thing}{uses}{level}")
}

impl Rename {
    pub(super) fn begin(&mut self, app: &App, under: &Under, at: [f32; 2]) -> Result<(), &'static str> {
        let defined = app.scripts_loaded().ok().and_then(|l| l.find(&under.word));
        let thing = defined.map_or_else(|| target(under), |item| Ok(Thing::Definition(item)))?;
        let was = match (thing, &under.name) {
            (Thing::Level(..), Some(name)) => name.name.clone(),
            _ => under.word.clone(),
        };
        self.on = Some(On { thing, name: was.clone(), was, at, asked: true, takes: None });
        Ok(())
    }

    /// The field over the name, while it is open.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(on) = &mut self.on else { return };
        let first = std::mem::take(&mut on.asked);
        if first {
            menu::open_here(ui, POPUP);
        }
        let Some(_over) = menu::over(ui, POPUP, on.at, size::EMPTY_WIDTH) else {
            if !first {
                self.on = None;
            }
            return;
        };
        let answer = layout::column(ui, |col| {
            col.gap(space::WORD);
            let entered = col.put(|w| {
                if first {
                    ui.set_keyboard_focus_here();
                }
                let tip = Tip::new("Its new name", "It and every use of it take the name: in the scripts, and the squads, orders and triggers that name it").key(Bound::Own("Return, Escape"));
                TextField::new("script-rename-name", tip, "A name", w).select_all().show(ui, &mut on.name);
                returned(ui)
            });
            let takes = on.takes(cx.app);
            let off = if on.name == on.was { Some("It has this name") } else { takes.as_ref().err().map(String::as_str) };
            let words = takes.as_ref().map_or_else(Clone::clone, |reach| renames(says(on.thing), *reach));
            col.put(|_| note(ui, &words));
            let answer = col.put(|_| menu::popup_actions(ui, "script-rename", "Rename", false, off));
            answer.or((entered && off.is_none()).then_some(true))
        });
        let Some(yes) = answer else { return };
        ui.close_current_popup();
        if let Some(on) = self.on.take().filter(|_| yes) {
            let done = match on.thing {
                Thing::Level(kind, index) => cx.app.rename_with_scripts(kind, index, &on.name).map(|_| ScriptUses::default()),
                Thing::Definition(item) => cx.app.rename_definition(item, &on.name).map(|reach| reach.level),
            };
            match done {
                Ok(level) if level.total() > 0 => {
                    cx.app.info(format!("{} is now {} in the scripts, and in {}", on.was, on.name, level.words()));
                }
                Ok(_) => cx.app.info(format!("{} is now {} in the level and its scripts", on.was, on.name)),
                Err(why) => cx.app.error(format!("Not renamed: {why}")),
            }
        }
    }
}

impl On {
    /// How many uses change with the name as it is typed, or why it can not
    /// have it.
    fn takes(&mut self, app: &mut App) -> Result<Reach, String> {
        if self.takes.as_ref().is_none_or(|(name, _)| *name != self.name) {
            let takes = match self.thing {
                Thing::Level(kind, index) => app.preview_script_rename(kind, index, &self.name).map(|uses| Reach { places: uses.total(), ..Reach::default() }),
                Thing::Definition(item) => app.preview_definition_rename(item, &self.name),
            };
            self.takes = Some((self.name.clone(), takes));
        }
        self.takes.as_ref().map_or(Ok(Reach::default()), |(_, takes)| takes.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_says_what_changes_with_the_name() {
        let level = ScriptUses { squads: 2, orders: 1, triggers: 0 };
        let says = |places, scripts, level| renames("script", Reach { places, scripts, level });
        let none = ScriptUses::default();
        assert_eq!(says(0, 0, none), "Renames the script. Nothing uses it");
        assert_eq!(says(5, 3, none), "Renames the script and its 5 uses in 3 scripts");
        assert_eq!(says(5, 3, level), "Renames the script and its 5 uses in 3 scripts, and changes 2 squads and 1 order in the level");
        assert_eq!(says(0, 0, level), "Renames the script, and changes 2 squads and 1 order in the level");
    }
}
