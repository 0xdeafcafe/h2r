//! How the level's light is drawn: two looks to go to and fro between, and
//! the renderer's own numbers for the baked light and the rest.

use crate::app::light_sets::{self, Apply, DialSet, Snapshot};
use crate::play::engine::Lighting;
use crate::play::look::Group;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::screens::world::{gauges, land};
use crate::ui::shell::Cx;

/// What a slot can be: the ways the level is lit, then the kept looks.
fn choices(sets: &[DialSet]) -> Vec<Snapshot> {
    Lighting::ALL.into_iter().map(Snapshot::Lighting).chain(sets.iter().map(|s| Snapshot::Set(s.name.clone()))).collect()
}

/// What an applied look lacked, or why it was not.
fn heard(done: Result<Apply, String>) -> Option<String> {
    match done {
        Ok(a) if a.missing.is_empty() => None,
        Ok(a) => Some(format!("This game has none of these, which the look has: {}", a.missing.join(", "))),
        Err(why) => Some(why),
    }
}

#[derive(Default)]
pub(super) struct Shown {
    /// The name the next kept look gets.
    name: String,
    said: Option<String>,
}

impl Shown {
    pub(super) fn flip(&mut self, cx: &mut Cx<'_, '_>) {
        self.said = heard(light_sets::flip(cx.app));
    }

    pub(super) fn compare(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        // A set is a set of these: they are read for one to be kept.
        cx.app.light_dials();
        let sets = match light_sets::sets(cx.app) {
            Ok((_, sets)) => sets,
            Err(why) => {
                land::say(ui, Level::Warning, &why);
                Vec::new()
            }
        };
        let of = choices(&sets);
        let words: Vec<String> = of.iter().map(Snapshot::label).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let on_b = cx.app.pairing.light_tools.on_b;
        let tip = Tip::new("Shows", "Goes from one look to the other and back. The day stays as it is").key(Bound::Own("\\"));
        let mut done = land::one_of(ui, "light-look", tip, &["The first", "The second"], usize::from(on_b)).map(|n| light_sets::choose(cx.app, n == 1));
        for (b, id, name) in [(false, "light-look-first", "The first"), (true, "light-look-second", "The second")] {
            let now = cx.app.pairing.light_tools.slot(b).clone();
            let on = of.iter().position(|s| *s == now).unwrap_or(usize::MAX);
            let tip = Tip::new(name, "A way the level is lit, or a look that was kept");
            let mut picked = None;
            land::property(ui, id, tip, None, |w| picked = Combo::new(id, tip, &now.label(), w).choose(ui, &words, on));
            if let Some(n) = picked.filter(|n| *n != on) {
                cx.app.pairing.light_tools.set_slot(b, of[n].clone());
                if cx.app.pairing.light_tools.on_b == b {
                    done = Some(light_sets::choose(cx.app, b));
                }
            }
        }
        if let Some(done) = done {
            self.said = heard(done);
        }
        self.kept(cx, &sets);
        if let Some(said) = &self.said {
            land::say(ui, Level::Warning, said);
        }
    }

    /// The looks of this level that were kept, and one more.
    fn kept(&mut self, cx: &mut Cx<'_, '_>, sets: &[DialSet]) {
        let ui = cx.ui;
        for set in sets {
            let id = format!("light-kept-{}", set.name);
            let hit = Row::new(&id, &set.name)
                .icon(Icon::Light)
                .list()
                .does("Puts this look on: its numbers, and every other one as the game has it")
                .trail_on_hover(Icon::Delete, "Remove", "The look is not kept any more. What is shown stays as it is")
                .show(ui);
            if hit.trail {
                self.said = light_sets::delete(cx.app, &set.name).err();
            } else if hit.clicked {
                self.said = heard(light_sets::apply(cx.app, &Snapshot::Set(set.name.clone())));
            }
        }
        let tip = Tip::new("Keep as", "The name the look as it is now is kept by, for this level");
        land::property(ui, "light-keep-name", tip, None, |w| {
            TextField::new("light-keep-name", tip, "A name", w).show(ui, &mut self.name);
        });
        let off = self.name.trim().is_empty().then_some("Give it a name first");
        let mut keep = false;
        let does = "Keeps the lighting, the sun and every number that was changed. One of the same name goes";
        land::acts(ui, |w| keep = Button::new("light-keep", "Keep this look", does).width(w).off(off).show(ui));
        if keep {
            match light_sets::save(cx.app, &self.name) {
                Ok(_) => (self.name, self.said) = (String::new(), None),
                Err(why) => self.said = Some(why),
            }
        }
    }
}

/// The renderer's numbers of `group`.
pub(super) fn numbers(cx: &mut Cx<'_, '_>, group: Group) {
    let all = cx.app.light_dials();
    if !gauges::rows(cx, &all, group) {
        land::say(cx.ui, Level::Info, "None of them is read yet");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_that_lacks_nothing_says_nothing() {
        let look = |missing: &[&str]| Apply { params: vec![], missing: missing.iter().map(|m| (*m).to_owned()).collect(), lighting: None, sun: None };
        assert_eq!(heard(Ok(look(&[]))), None);
        assert!(heard(Ok(look(&["sky.old"]))).unwrap().ends_with("sky.old"));
        assert_eq!(heard(Err("no".into())).as_deref(), Some("no"));
        assert_eq!(choices(&[]).len(), Lighting::ALL.len());
    }
}
