//! The levels of the disc that the browser cuts ready-made structures from,
//! in the Library under those that are cut (docs/apps/studio/structure-pack.md,
//! "In the browser"). A press on a level cuts it; nothing is cut or kept by
//! itself.

use crate::app::structure_cuts::Level as Source;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::words;
use crate::ui::screens::parts::says;
use crate::ui::shell::Cx;

use super::land;

const KEEPS: &str = "Press a level to cut the structures out of it. They stay in this browser, marked as built from your disc, and are never sent or shared.";
const NONE: &str = "This disc has none of the levels that structures are cut from.";

fn count(n: usize) -> String {
    format!("{} structure{}", words::thousands(n), if n == 1 { "" } else { "s" })
}

fn finds(level: &Source<'_>, find: &str) -> bool {
    let find = find.to_lowercase();
    level.of.title.to_lowercase().contains(&find) || level.of.name.to_lowercase().contains(&find)
}

/// The list, folded by its band. `alone` says that the Library shows nothing
/// but structures; else a search leaves the levels it does not find out.
pub(super) fn draw(cx: &mut Cx<'_, '_>, shut: &mut bool, find: &str, alone: bool) {
    let ui = cx.ui;
    let searched = !alone && !find.is_empty();
    let off = cx.app.structure_cut_off();
    let no_disc = cx.app.start.disc.is_none();
    let cuts = &cx.app.structure_cuts;
    let levels: Vec<Source<'_>> = cuts.levels().filter(|l| !searched || finds(l, find)).collect();
    if searched && levels.is_empty() {
        return;
    }
    let there = levels.iter().filter(|l| l.there).count();
    let note = if levels.is_empty() { String::new() } else { format!("{there} of {} levels", levels.len()) };
    let mut open = !*shut;
    form::band(ui, "structure-cuts", "Structures of your disc", &note, &mut open);
    *shut = !open;
    if !open {
        return;
    }
    if no_disc {
        return says(ui, Level::Info, off.unwrap_or(NONE));
    }
    if levels.is_empty() {
        return says(ui, Level::Info, NONE);
    }
    says(ui, Level::Info, KEEPS);
    let (mut cut, mut stop) = (None, false);
    for level in levels {
        let (name, title) = (&level.of.name, &level.of.title);
        let cutting = cuts.cutting() == Some(name.as_str());
        let note = if cutting { "being cut".to_owned() } else if level.there { "here".to_owned() } else { count(level.of.structures) };
        let off = if level.there { Some("Its structures are listed above already") } else { off };
        let id = format!("structure-cut-{name}");
        let row = Row::new(&id, title).list().icon(if level.there { Icon::Done } else { Icon::Knife }).note(&note).dim(level.there).off(off);
        let does = format!("Cuts {} out of {title} and keeps them in this browser", count(level.of.structures));
        let hit = row.does(&does).show(ui);
        if hit.clicked || hit.opened {
            cut = Some(name.clone());
        }
        if let Some(why) = cuts.problem(name) {
            says(ui, Level::Warning, why);
        }
        if let Some((words, done)) = cuts.progress().filter(|_| cutting) {
            says(ui, Level::Info, &words);
            land::progress(ui, done);
            land::acts(ui, |w| stop |= Button::new("structure-cut-stop", "Stop", "Ends the cut. Nothing of this level is kept").width(w).show(ui));
        }
    }
    if stop {
        cx.app.stop_structure_cut();
    } else if let Some(Err(why)) = cut.map(|level| cx.app.cut_structures(&level)) {
        cx.app.info(why);
    }
}
