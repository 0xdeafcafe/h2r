//! Renaming the thing under the cursor where it stands in the text: the
//! level's thing and every use of its name in the scripts, in one step to
//! undo (docs/apps/studio/design/scripts.md, "Renaming").

use scenario_edit::NameKind;
use script_names::Target;

use super::text::Under;
use crate::app::App;
use crate::ui::kit::field::{TextField, note, returned};
use crate::ui::kit::layout;
use crate::ui::kit::menu;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

const POPUP: &str = "##script-rename";

struct On {
    kind: NameKind,
    index: usize,
    was: String,
    name: String,
    at: [f32; 2],
    asked: bool,
    /// The name last looked at, and how many uses change with it.
    takes: Option<(String, Result<usize, String>)>,
}

#[derive(Default)]
pub(super) struct Rename {
    on: Option<On>,
}

/// What can not be renamed here, and what to do.
pub(super) enum Not {
    /// A script or a global: Replace all does it.
    Replaced(String),
    Never(&'static str),
}

/// The kind and place in the level of what `under` names.
fn target(under: &Under) -> Result<(NameKind, usize), Not> {
    let Some(name) = &under.name else {
        return Err(Not::Never("Put the cursor on the name of a squad or a trigger volume to rename it"));
    };
    match name.target.as_ref() {
        Some(Target::Level { block, indices }) => {
            let kind = match block.as_str() {
                "trigger_volumes" => NameKind::Volume,
                "squads" => NameKind::Squad,
                _ => return Err(Not::Never("Only a squad and a trigger volume take their uses in the scripts with them. Others are renamed on the level's page")),
            };
            indices.first().map(|n| (kind, *n)).ok_or(Not::Never("The level has nothing by that name"))
        }
        _ => Err(Not::Never("That is not a thing of this level, so it keeps its name")),
    }
}

fn says(kind: NameKind) -> &'static str {
    if kind == NameKind::Squad { "squad" } else { "volume" }
}

impl Rename {
    pub(super) fn begin(&mut self, app: &App, under: &Under, at: [f32; 2]) -> Result<(), Not> {
        if app.scripts_loaded().is_ok_and(|l| l.find(&under.word).is_some()) {
            return Err(Not::Replaced(under.word.clone()));
        }
        let (kind, index) = target(under)?;
        let was = under.name.as_ref().map(|n| n.name.clone()).unwrap_or_default();
        self.on = Some(On { kind, index, name: was.clone(), was, at, asked: true, takes: None });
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
                let tip = Tip::new("Its new name", "The level's thing and every use of it in the scripts take it").key(Bound::Own("Return, Escape"));
                TextField::new("script-rename-name", tip, "A name", w).select_all().show(ui, &mut on.name);
                returned(ui)
            });
            let takes = on.takes(cx.app);
            let off = if on.name == on.was { Some("It has this name") } else { takes.as_ref().err().map(String::as_str) };
            let words = match &takes {
                Ok(0) => format!("Renames the {}. No script uses it", says(on.kind)),
                Ok(1) => format!("Renames the {} and its 1 use in the scripts", says(on.kind)),
                Ok(n) => format!("Renames the {} and its {n} uses in the scripts", says(on.kind)),
                Err(why) => why.clone(),
            };
            col.put(|_| note(ui, &words));
            let answer = col.put(|_| menu::popup_actions(ui, "script-rename", "Rename", false, off));
            answer.or((entered && off.is_none()).then_some(true))
        });
        let Some(yes) = answer else { return };
        ui.close_current_popup();
        if let Some(on) = self.on.take().filter(|_| yes) {
            match cx.app.rename_with_scripts(on.kind, on.index, &on.name) {
                Ok(_) => cx.app.info(format!("{} is now {} in the level and its scripts", on.was, on.name)),
                Err(why) => cx.app.error(format!("Not renamed: {why}")),
            }
        }
    }
}

impl On {
    /// How many uses change with the name as it is typed, or why it can not
    /// have it.
    fn takes(&mut self, app: &mut App) -> Result<usize, String> {
        if self.takes.as_ref().is_none_or(|(name, _)| *name != self.name) {
            let takes = app.preview_script_rename(self.kind, self.index, &self.name).map(|uses| uses.total());
            self.takes = Some((self.name.clone(), takes));
        }
        self.takes.as_ref().map_or(Ok(0), |(_, takes)| takes.clone())
    }
}
