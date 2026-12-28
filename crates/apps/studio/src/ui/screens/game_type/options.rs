//! The Options pane (docs/apps/studio/design/game-types.md, "Options"):
//! what each option the script declares starts at, and the light its
//! matches play under. A change rewrites that one value of the text.

use dear_imgui_rs::{NumericFormat, SliderFlags, Ui};

use super::super::parts::{opens, words_in};
use super::check;
use crate::app::{Action, Doc, rules_edit::RulesEditor};
use crate::app::rules_edit::form::{Light, Read};
use crate::ui::kit::button::{Button, Tone, tick};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, Slider};
use crate::ui::kit::form::{self, Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::bar;
use crate::ui::kit::layout::{self, Area, Dock, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;
use ::rules::form::{Declared, Holds};

/// Which bands are open.
pub(super) struct Side {
    options: bool,
    details: bool,
    picked: Option<String>,
    light: bool,
    requirements: check::Requirements,
    /// The pane of the running match shows the level's labels.
    pub(super) labels: bool,
}

impl Default for Side {
    fn default() -> Self {
        Self { options: true, details: true, picked: None, light: true, requirements: Default::default(), labels: false }
    }
}

/// What a row asks for.
enum Asked {
    Option(String, i32),
    Setting(&'static str, Option<i32>),
    /// Go to where the option of this name is declared.
    Declared(String),
}

/// Steps taken by the Options form or the Match controls.
pub(super) fn history(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let undo = cx.app.game_type_steps(true, crate::app::step_words::LISTED);
    let redo = cx.app.game_type_steps(false, crate::app::step_words::LISTED);
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    dock.top(size::PANE_TOOLS, |area| bar::pane_bar(ui, "rules-history-tools", area.width(), 0.0, |end, _| {
        if end != bar::End::Left {
            return;
        }
        let back = Button::new("rules-history-undo", "Undo", "Takes back the most recent change shown in this pane").icon(Icon::Undo)
            .off(undo.is_empty().then_some("There are no changes to undo"));
        if bar::centred(ui, size::button(), || back.show(ui)) {
            cx.actions.push(Action::UndoDoc(Doc::Rules));
        }
        bar::next(ui);
        let on = Button::new("rules-history-redo", "Redo", "Restores the last change undone here").icon(Icon::Redo)
            .off(redo.is_empty().then_some("There are no changes to redo"));
        if bar::centred(ui, size::button(), || on.show(ui)) {
            cx.actions.push(Action::RedoDoc(Doc::Rules));
        }
    }));
    dock.rest().scroll(ui, "##rules-history", |col| col.put(|_| {
        if undo.is_empty() && redo.is_empty() {
            words_in(ui, "No changes in this tab yet.");
        }
        for (i, title) in redo.iter().enumerate().rev() {
            Row::new(&format!("rules-history-redo-{i}"), title).icon(Icon::Redo).note("Undone").show(ui);
        }
        for (i, title) in undo.iter().enumerate() {
            Row::new(&format!("rules-history-undo-{i}"), title).icon(Icon::Clock).show(ui);
        }
    }));
}

/// What a row's name, its mark or a value dropped on it does.
fn hits(hit: RowHit, name: &str, was: i32, read: impl Fn(&str) -> Option<i32>) -> Option<Asked> {
    if hit.selected || hit.edit {
        return Some(Asked::Declared(name.to_owned()));
    }
    if hit.reset {
        return Some(Asked::Option(name.to_owned(), was));
    }
    let copied = hit.copied.as_deref().and_then(read)?;
    Some(Asked::Option(name.to_owned(), copied))
}

/// The value a dragged mark's words are for `o`, when it takes it.
fn dropped(o: &Declared, words: &str) -> Option<i32> {
    let value = match o.holds {
        Holds::Number | Holds::Time => words.trim_end_matches(" s").parse().ok()?,
        Holds::Switch | Holds::Choice => (o.lo..=o.hi).find(|v| o.words(*v) == words)?,
    };
    (o.lo..=o.hi).contains(&value).then_some(value)
}

/// What an option takes, for its tooltip: `1 to 5, kill_points`.
fn limits(o: &Declared) -> String {
    match o.holds {
        Holds::Number | Holds::Time => format!("{} to {}, {} in the script", o.words(o.lo), o.words(o.hi), o.name),
        Holds::Switch | Holds::Choice => format!("{} in the script", o.name),
    }
}

/// An option with at most this many values to go through is a slider.
const SLIDES: i32 = 100;

fn option(ui: &Ui, o: &Declared, was: Option<&Declared>) -> Option<Asked> {
    let before = was.map_or(o.default, |w| w.default);
    let change = if before == o.default { Change::None } else { Change::Everywhere };
    let (now, then, note) = (o.words(o.default), was.map_or(String::new(), |w| w.words(before)), limits(o));
    let tip = Tip::new(&o.label, if o.about.is_empty() { "What this option starts at" } else { &o.about }).note(&note);
    let id = format!("rules-option-{}", o.name);
    let property = Property { id: &id, tip, change, was: &then, value: &now, ..Property::default() };
    let field = format!("{id}-value");
    let mut to = None;
    let hit = property.show(ui, |w, _| match o.holds {
        Holds::Number | Holds::Time if o.hi.saturating_sub(o.lo) <= SLIDES => {
            let mut value = o.default as f32;
            let format = if matches!(o.holds, Holds::Time) { "%.0f s" } else { "%.0f" };
            let format = NumericFormat::new(format).expect("a valid float format");
            // The page's edits of one option in a row are one step to undo.
            if Slider::typed(ui, &format!("##{field}"), tip, &mut value, w, [o.lo as f32, o.hi as f32], format, SliderFlags::ALWAYS_CLAMP) {
                to = Some((value.round() as i32).clamp(o.lo, o.hi));
            }
        }
        Holds::Number | Holds::Time => {
            let mut value = o.default as f32;
            let number = Number::new(&field, tip, w).step(1.0, 0).unit(o.unit()).ends([o.lo as f32, o.hi as f32]).change(change);
            if number.show(ui, &mut value) {
                to = Some((value.round() as i32).clamp(o.lo, o.hi));
            }
        }
        Holds::Switch => {
            let mut on = o.default != 0;
            if tick(ui, &field, &tip, &mut on, None) {
                to = Some(i32::from(on));
            }
        }
        Holds::Choice => {
            let names: Vec<&str> = o.names.iter().map(String::as_str).collect();
            let on = usize::try_from(o.default - o.lo).unwrap_or(0);
            to = Combo::new(&field, tip, &now, w).change(change).choose(ui, &names, on).map(|n| o.lo + n as i32);
        }
    });
    match to.filter(|v| *v != o.default) {
        Some(value) => Some(Asked::Option(o.name.clone(), value)),
        None => hits(hit, &o.name, before, |words| dropped(o, words)),
    }
}

/// What each of the light's settings does.
fn light_does(name: &str) -> (&'static str, &'static str) {
    match name {
        "time_of_day" => ("Hour", "The hour a match starts at. As the Map keeps the light the map was made with"),
        "day_night" => ("Sun moves", "The sun goes round while the match plays"),
        _ => ("A day lasts", "How long a whole day takes to play while the sun moves"),
    }
}

/// A line of the script's `settings` that says what light it is played
/// under. Its lowest value is the map's own, which takes the line out.
fn light(ui: &Ui, l: &Light, was: Option<&Light>, off: Option<&str>) -> Option<Asked> {
    let before = was.and_then(|w| w.value);
    let change = if before == l.value { Change::None } else { Change::Everywhere };
    let value = l.value.unwrap_or(l.lo);
    let (now, then) = (l.words(value), l.words(before.unwrap_or(l.lo)));
    let (label, does) = light_does(l.name);
    let note = format!("{} in the script's settings", l.name);
    let tip = Tip::new(label, does).note(&note);
    let id = format!("rules-setting-{}", l.name);
    let property = Property { id: &id, tip, change, was: &then, value: &now, off, ..Property::default() };
    let field = format!("{id}-value");
    let mut to = None;
    let hit = property.show(ui, |w, _| {
        if l.name == "day_night" {
            let mut on = value != 0;
            if tick(ui, &field, &tip, &mut on, off) {
                to = Some(i32::from(on));
            }
            return;
        }
        let names: Vec<String> = (l.lo..=l.hi).map(|v| l.words(v)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = usize::try_from(value - l.lo).unwrap_or(0);
        let combo = Combo::new(&field, tip, &now, w).change(change).off(off);
        to = combo.choose(ui, &names, on).map(|n| l.lo + n as i32);
    });
    if let Some(v) = to.filter(|v| *v != value) {
        return Some(Asked::Setting(l.name, (v != l.lo).then_some(v)));
    }
    hit.reset.then_some(Asked::Setting(l.name, before))
}

/// Every row of what the script declares.
fn rows(ui: &Ui, side: &mut Side, read: &Read, was: &Read, rules: &RulesEditor) -> Option<Asked> {
    let mut asked = None;
    let count = read.options.len();
    if opens(ui, "rules-options", "Script defaults", &count.to_string(), &mut side.options) {
        if count == 0 {
            words_in(ui, "Add an option to the script to set its starting value here.");
        }
        for o in &read.options {
            if let Some(action) = option(ui, o, was.options.iter().find(|w| w.name == o.name)) {
                side.picked = Some(o.name.clone());
                asked = Some(action);
            }
        }
    }
    let declarations = || rules.analysis.outline.iter().filter(|s| s.detail.starts_with("option:"));
    if asked.is_none() && let Some(item) = declarations().find(|s| (s.range.0..s.range.1).contains(&rules.cursor)) {
        side.picked = Some(item.name.clone());
    }
    let picked = read.options.iter().find(|o| Some(&o.name) == side.picked.as_ref()).or(read.options.first());
    if let Some(o) = picked && opens(ui, "rules-option-info", &o.label, "", &mut side.details) {
        if !o.about.is_empty() {
            words_in(ui, &o.about);
        }
        let range = matches!(o.holds, Holds::Number | Holds::Time).then(|| format!("Range  {} to {}", o.words(o.lo), o.words(o.hi)));
        let label = declarations().find(|s| s.name == o.name).map(|item| {
            let line = rules.text[..item.at].matches('\n').count() + 1;
            format!("Declaration, line {line}")
        });
        if range.is_some() || label.is_some() {
            let jump = label.as_deref().map(|label| Button::new("rules-declaration", label, "Show this option in the script").tone(Tone::Link));
            let right = jump.as_ref().map_or(0.0, |jump| jump.natural(ui));
            bar::pane_bar(ui, "rules-option-detail", ui.content_region_avail()[0], right, |end, w| match end {
                bar::End::Left => {
                    if let Some(range) = &range {
                        bar::word(ui, range);
                    }
                }
                bar::End::Right => {
                    if jump.as_ref().is_some_and(|jump| bar::centred(ui, size::button(), || jump.width(w).show(ui))) {
                        asked = Some(Asked::Declared(o.name.clone()));
                    }
                }
            });
        }
    }
    if opens(ui, "rules-light", "Time of day", "", &mut side.light) {
        let moves = read.light.iter().any(|l| l.name == "day_night" && l.value == Some(1));
        for l in &read.light {
            let off = (l.name == "day_length" && !moves).then_some("The sun does not move: turn that on first");
            asked = light(ui, l, was.light.iter().find(|w| w.name == l.name), off).or(asked);
        }
        words_in(ui, "Seen in a match with Lighting set to Evolve");
    }
    asked
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, side: &mut Side) {
    let ui = cx.ui;
    let area = Area::here(ui, cx.room);
    let rules = &mut cx.app.rules;
    // What is dragged or typed in one go is one step to undo.
    if !ui.is_any_item_active() {
        rules.form.seal();
    }
    let read = rules.form_read().clone();
    if let Some(why) = &read.problem {
        let go = Button::new("rules-options-problem", "Go to the problem", why).icon(Icon::Error).tone(Tone::Plain);
        let pressed = layout::column(ui, |col| {
            col.inset(Pad::sides(space::EDGE, space::ICON), |col| {
                col.put(|w| feedback::message(ui, Level::Error, "The script does not compile", w));
            });
            col.put(|_| words_in(ui, "Fix the problem to edit the defaults."));
            col.inset(Pad::sides(space::EDGE, 0.0), |col| {
                col.put(|w| go.key(Bound::Panel("The next problem")).width(go.natural(ui).min(w)).show(ui))
            })
        });
        if pressed {
            super::problems::step(cx.app, false);
        }
        return;
    }
    let was = rules.form_was().clone();
    rules.refresh();
    let mut asked = None;
    area.scroll(ui, "##rules-options", |col| {
        let names = read.options.iter().map(|o| o.label.as_str()).chain(read.light.iter().map(|l| light_does(l.name).0));
        col.put(|_| asked = form::names_whole(ui, names, || rows(ui, side, &read, &was, &cx.app.rules)));
        col.put(|_| check::requirements(cx, &mut side.requirements));
    });
    let rules = &mut cx.app.rules;
    let done = match asked {
        None => return,
        Some(Asked::Option(name, value)) => rules.set_option(&name, value),
        Some(Asked::Setting(name, value)) => rules.set_setting(name, value),
        Some(Asked::Declared(name)) => {
            let at = rules.analysis.outline.iter().find(|s| s.name == name).map(|s| s.at);
            if let Some(at) = at {
                rules.jump(at);
            }
            Ok(())
        }
    };
    if let Err(why) = done {
        cx.app.error(why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_dropped_is_read_as_the_option_it_lands_on_takes_it() {
        let mut r = RulesEditor::default();
        r.set_text(
            "rules \"T\" 1\ntype slayer\noption a: int 1..5 = 1 \"A\"\noption b: bool = true \"B\"\n\non tick { }\n".to_owned(),
        );
        let read = r.form_read().clone();
        assert_eq!(read.problem, None);
        let [a, b] = &read.options[..] else { panic!("two options") };
        assert_eq!((dropped(a, "3"), dropped(a, "9"), dropped(a, "On")), (Some(3), None, None));
        assert_eq!((dropped(b, "Off"), dropped(b, "3")), (Some(0), None));
        assert_eq!(limits(a), "1 to 5, a in the script");
    }

    #[test]
    fn the_first_value_of_each_of_the_lights_settings_is_the_maps_own() {
        let mut r = RulesEditor::default();
        for l in &r.form_read().light {
            assert_eq!(l.words(l.lo), if l.name == "day_night" { "Off" } else { "As the Map" }, "{}", l.name);
        }
    }
}
