//! The Help pane: the thing under the cursor with its picture, the call it
//! is in, and where else the level uses that call
//! (docs/apps/studio/design/scripts.md, "Help").

use std::ops::Range;

use hs::Item;

use super::find::Uses;
use super::shown;
use super::text::Under;
use crate::app::scripts::nav::Key as DraftKey;
use crate::app::{Action, App, ScriptAction};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::paragraph;
use crate::ui::screens::parts::{button, fact, inset, level_things as thing, opens, words_in};
use crate::ui::shell::Cx;

/// How many calls near it are listed.
const NEAR: usize = 4;

/// Another place of the level that makes the same call.
struct Example {
    item: Item,
    name: String,
    range: Range<usize>,
    line: usize,
    words: String,
}

/// What the level does with one call, worked out when the call changes.
struct Level {
    call: String,
    compiles: u64,
    times: usize,
    example: Option<Example>,
}

pub(super) struct Help {
    about: bool,
    used: bool,
    near: bool,
    level: Option<Level>,
}

impl Default for Help {
    fn default() -> Self {
        Self { about: true, used: true, near: true, level: None }
    }
}

/// What Help asks of the page.
pub(super) enum Ask {
    Go(Item, Range<usize>),
    Uses,
}

/// The type of a value, as a person says it.
fn takes(ty: &str) -> String {
    match ty {
        "ai" => "A squad, or one in it".to_owned(),
        "ai_command_script" => "A command script".to_owned(),
        "ai_orders" => "Orders for a squad".to_owned(),
        "trigger_volume" => "A trigger volume".to_owned(),
        "object_list" => "Some objects".to_owned(),
        "object_name" => "An object with a name".to_owned(),
        "boolean" => "True or false".to_owned(),
        "short" | "long" => "A whole number".to_owned(),
        "real" => "A number".to_owned(),
        "string" => "Words".to_owned(),
        "void" => "Nothing".to_owned(),
        "script" => "A script".to_owned(),
        other => format!("{}: {other}", crate::app::pools::words(other)),
    }
}

impl Help {
    fn level(&mut self, app: &App, call: &str) -> &Level {
        let compiles = app.scripts.compiles;
        if self.level.as_ref().is_none_or(|l| l.call != call || l.compiles != compiles) {
            let here = shown(app, |l, e, _| l.entries.iter().position(|x| std::ptr::eq(x, e))).flatten();
            let texts = || app.scripts_loaded().map_or(&[][..], |l| l.entries.as_slice());
            let sources = || texts().iter().map(|e| e.source.source.as_str());
            // Another script's call says more than the one being typed.
            let not = here.zip(shown(app, |_, _, d| d.caret.at));
            let example = script_steps::example(sources(), call, not).map(|(n, range, words)| {
                let e = &texts()[n].source;
                Example { item: e.item, name: e.name.clone(), line: e.source[..range.start].matches('\n').count() + 1, range, words }
            });
            let times = script_steps::places(sources(), call);
            self.level = Some(Level { call: call.to_owned(), compiles, times, example });
        }
        self.level.as_ref().expect("made above")
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, under: Option<&Under>, uses: &Uses) -> Option<Ask> {
        let (ui, room) = (cx.ui, cx.room);
        let Some(under) = under.filter(|u| u.name.is_some() || u.call.is_some()) else {
            feedback::empty(ui, "script-help-none", Icon::Help, "Nothing under the cursor", "Put the cursor on a name or in a call to read about it", None, room);
            return None;
        };
        let mut ask = None;
        Area::here(ui, room).scroll(ui, "##script-help", |col| {
            if let Some(name) = &under.name {
                col.put(|w| thing::picture(cx, name, Area::here(ui, [w, size::SCRIPT_PICTURE])));
                let about = thing::about(cx.app, name);
                col.put(|_| {
                    Row::new("script-help-thing", if about.is_empty() { &name.name } else { &about }).icon(thing::icon_of(name)).does(&name.detail).show(ui);
                });
                if let Some(target) = &name.target {
                    let go = Button::new("script-help-show", "Show in level", "Goes to it where the level keeps it").tone(Tone::Link);
                    if col.put(|_| button(ui, go)) {
                        cx.actions.push(Action::Script(ScriptAction::OpenName(target.clone())));
                    }
                }
                let words = uses.words();
                if uses.count() > 0 && col.put(|_| button(ui, Button::new("script-help-uses", &words, "Lists every line that names it").tone(Tone::Link))) {
                    ask = Some(Ask::Uses);
                }
            }
            let Some(call) = &under.call else { return };
            if col.put(|_| opens(ui, "script-help-call", call, "", &mut self.about)) {
                col.put(|_| call_words(cx, under, call));
            }
            let level = self.level(cx.app, call);
            let times = match level.times {
                1 => "Once".to_owned(),
                n => format!("{n} times"),
            };
            let example = level.example.as_ref().map(|e| (e.item, e.name.clone(), e.range.clone(), e.line, e.words.clone()));
            if col.put(|_| opens(ui, "script-help-used", "Used on this level", &times, &mut self.used)) {
                match example {
                    Some((item, name, range, line, words)) => {
                        col.put(|_| inset(ui, Pad::all(space::EDGE), |w| paragraph(ui, &words, t::TEXT, w)));
                        let place = format!("{name}, line {line}");
                        let hit = col.put(|_| Row::new("script-help-example", &place).icon(Icon::Script).note("Go to it").does("Shows this call in its script").show(ui));
                        if hit.clicked || hit.opened {
                            ask = Some(Ask::Go(item, range));
                        }
                    }
                    None => col.put(|_| words_in(ui, "No other script calls it")),
                }
            }
            let near = near(cx.app, call);
            if !near.is_empty() && col.put(|_| opens(ui, "script-help-near", "Near it", "", &mut self.near)) {
                for name in near {
                    let says = script_steps::does(&name).unwrap_or("Puts its name in the finder");
                    let hit = col.put(|_| Row::new(&format!("script-near-{name}"), &name).icon(Icon::Script).does(says).show(ui));
                    if hit.clicked && let Some((n, range, _)) = first(cx.app, &name) {
                        ask = Some(Ask::Go(n, range));
                    }
                }
            }
        });
        ask
    }
}

/// What a call does, takes and gives back.
fn call_words(cx: &Cx<'_, '_>, under: &Under, call: &str) {
    let ui = cx.ui;
    let Some(b) = &under.builtin else {
        let kind = cx.app.scripts_loaded().ok().and_then(|l| l.entry(l.find(call)?)).map(|e| super::side::kind_words(&e.kind));
        return words_in(ui, kind.map_or("The game's own word: it has no page of its own", |_| "A script of this level"));
    };
    let says = b.doc.as_deref().or(b.usage.as_deref()).or(script_steps::does(call));
    words_in(ui, says.unwrap_or("Nothing says what it does. A script listing chosen in Functions can"));
    if b.own_arguments {
        words_in(ui, "It reads what it takes itself, so that is not listed here.");
    } else {
        for (n, ty) in b.parameters.iter().enumerate() {
            let name = if b.parameters.len() == 1 { "Takes".to_owned() } else { format!("Takes {}", n + 1) };
            fact(ui, &format!("script-help-takes-{n}"), &name, ty, &takes(ty));
        }
    }
    fact(ui, "script-help-gives", "Gives back", &b.returns, &takes(&b.returns));
}

/// The level's calls whose names are most like `call`: the ones that share
/// the longest start with it.
fn near(app: &App, call: &str) -> Vec<String> {
    let Ok(l) = app.scripts_loaded() else { return Vec::new() };
    let start = |name: &str| name.bytes().zip(call.bytes()).take_while(|(a, b)| a == b).count();
    let least = call.find('_').map_or(call.len(), |n| n + 1);
    let mut all: Vec<&str> = (0..l.naming.len()).filter_map(|n| l.naming.name(n)).filter(|n| *n != call && start(n) >= least).collect();
    all.sort_by_key(|n| (std::cmp::Reverse(start(n)), n.len(), *n));
    all.dedup();
    all.into_iter().take(NEAR).map(str::to_owned).collect()
}

fn first(app: &App, call: &str) -> Option<(Item, Range<usize>, DraftKey)> {
    let l = app.scripts_loaded().ok()?;
    let (n, range, _) = script_steps::example(l.entries.iter().map(|e| e.source.source.as_str()), call, None)?;
    let e = &l.entries[n];
    Some((e.source.item, range, DraftKey::of(&l.map, e)))
}
