//! The text of the definition shown (docs/apps/studio/design/scripts.md,
//! "The text"): typed in where it stands, coloured and checked as it is,
//! over `ui::kit::code`. A name is a link with Cmd held.

use std::ops::Range;

use code_edit::{Completion, Language as CodeLanguage, Token};
use dear_imgui_rs::{Key, ListClipper, Ui};
use scenario_edit::layout;

use super::{Wrong, found};
use crate::app::scripts::nav::code::{self, Analysis, Language};
use crate::app::scripts::nav::{self, Draft, Goes, Key as DraftKey};
use crate::app::scripts::{Entry, Loaded, Target};
use crate::app::{App, rules_edit};
use crate::theme::Fonts;
use crate::ui::kit::button::Button;
use crate::ui::kit::code::{Fault, FaultAction, LineMark, View};
use crate::ui::kit::field::{note, search};
use crate::ui::kit::layout::Area;
use crate::ui::kit::{menu, row::Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::screens::game_type::conflict_controls;

const INSERT: &str = "##script-insert-list";
const INSERT_W: f32 = size::FORM_W;
const INSERT_ROWS: usize = 16;

/// The language service for the level as it is, and the last text it read.
#[derive(Default)]
pub(super) struct Code {
    /// The map, compiles, undo steps and scenario revision `language` is of.
    stamp: (String, u64, (usize, usize), u64),
    names: Option<script_names::Index>,
    language: Option<Language>,
    generation: u64,
    /// The definition, the other definitions' headers, the text and its
    /// colours and problems.
    read: Option<Read>,
}

struct Read {
    key: DraftKey,
    ahead: String,
    text: String,
    analysis: Analysis,
    generation: u64,
}

impl Code {
    /// The language, the headers ahead of `key`'s text and what `text`
    /// reads as; worked out again only when one of them changed.
    fn read(&mut self, app: &App, l: &Loaded, key: &DraftKey, text: &str) -> (&Language, &Read) {
        let depth = app.scripts.edit.as_ref().map_or((0, 0), |d| d.depth());
        let stamp = (l.map.clone(), app.scripts.compiles, depth, app.session.world_rev());
        let names = app.level_name_index();
        if self.stamp != stamp || self.names.as_ref().is_none_or(|old| !old.same_snapshot(&names)) {
            self.stamp = stamp;
            self.names = Some(names);
            self.language = Some(Language::new(app.script_context(l)));
            self.generation = self.generation.wrapping_add(1);
            self.read = None;
        }
        let language = self.language.as_ref().expect("built above");
        if self.read.as_ref().is_none_or(|r| r.key != *key || r.text != text) {
            let ahead = match self.read.take() {
                Some(r) if r.key == *key => r.ahead,
                _ => language.declarations(l, key),
            };
            let analysis = language.source(&ahead, text).analyse();
            self.read = Some(Read { key: key.clone(), ahead, text: text.to_owned(), analysis, generation: self.generation });
        }
        (language, self.read.as_ref().expect("read above"))
    }
}

struct HaloScript<'a> {
    language: &'a Language,
    read: &'a Read,
    app: &'a App,
    loaded: &'a Loaded,
    entry: &'a Entry,
}

impl HaloScript<'_> {
    fn source<'a>(&'a self, text: &'a str) -> code::Source<'a> {
        self.language.source(&self.read.ahead, text)
    }

    fn level_target(&self, text: &str, byte: usize) -> Option<script_names::Target> {
        self.source(text).level_name_at(byte).and_then(|name| name.target)
    }

    fn completions_from(text: &str, byte: usize, choices: Vec<code::Choice>) -> Vec<Completion> {
        let from = code::word_start(text, byte);
        choices.into_iter()
            .map(|choice| rules_edit::code_completion(text, from..byte, editor_choice(choice)))
            .collect()
    }
}

fn editor_choice(choice: code::Choice) -> rules_edit::Choice {
    rules_edit::Choice {
        label: choice.label,
        detail: choice.detail,
        doc: choice.doc,
        edit: choice.edit,
        map_name: choice.map_name,
        secondary: choice.secondary,
        replacement: choice.replacement,
    }
}

impl CodeLanguage for HaloScript<'_> {
    fn id(&self) -> &str { "haloscript" }

    fn tokens(&self, text: &str) -> Vec<Token> {
        if text == self.read.text {
            rules_edit::code_tokens(text, &self.read.analysis.spans)
        } else {
            rules_edit::code_tokens(text, &self.source(text).spans())
        }
    }

    fn completions(&self, text: &str, byte: usize) -> Vec<Completion> {
        Self::completions_from(text, byte, self.source(text).completions(byte))
    }

    fn completion_menu(&self, text: &str, byte: usize, typed: Option<char>, manual: bool, already_open: bool) -> Vec<Completion> {
        let source = self.source(text);
        let menu = if manual && !already_open {
            source.open(byte, true)
        } else {
            let open = code::Menu { manual, ..Default::default() };
            source.menu(byte, typed, already_open.then_some(&open))
        };
        menu.map_or_else(Vec::new, |m| Self::completions_from(text, byte, m.choices))
    }

    fn hover(&self, text: &str, byte: usize) -> Option<String> {
        let hover = self.source(text).hover(byte);
        let link = self.level_target(text, byte).map(|_| "opens the level definition".to_owned())
            .or_else(|| {
                nav::goes(self.loaded, self.entry, text, byte)
                    .and_then(|to| describe(self.app, self.loaded, self.entry, to).ok())
            })
            .map(|link| format!("{} {link}", host_shell::words::keys("Cmd+click")));
        match (hover, link) {
            (Some(hover), Some(link)) => Some(format!("{hover}\n\n{link}")),
            (hover, link) => hover.or(link),
        }
    }

    fn signature(&self, text: &str, byte: usize) -> Option<String> {
        self.source(text).signature(byte)
    }

    fn is_link(&self, text: &str, byte: usize) -> bool {
        self.level_target(text, byte).is_some()
            || nav::goes(self.loaded, self.entry, text, byte).is_some()
            || self.definition(text, byte).is_some()
    }

    fn definition(&self, text: &str, byte: usize) -> Option<usize> {
        self.source(text).definition(byte)
    }

    fn uses(&self, text: &str, byte: usize) -> Vec<Range<usize>> {
        self.source(text).uses(byte)
    }

    fn format(&self, text: &str) -> Option<String> { hs::ide::format(text).ok() }

    fn folds(&self, text: &str) -> Vec<Range<usize>> {
        rules_edit::code_folds(text, hs::ide::folding_ranges(text).into_iter().map(|f| (f.start_line, f.end_line)))
    }

    fn pairs(&self) -> &[(char, char)] { &[('(', ')'), ('"', '"')] }

    fn line_comment(&self) -> &str {
        ";"
    }
}

/// What **Insert** finds and the row picked.
#[derive(Default)]
struct Insert {
    find: String,
    at: usize,
}

/// What the cursor is on, for Help, the finder and Rename.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Under {
    /// The whole name, or nothing in a gap.
    pub word: String,
    /// The thing of the level it names.
    pub name: Option<script_names::Name>,
    /// The call it is in, or is the name of.
    pub call: Option<String>,
    /// The game's function of that name.
    pub builtin: Option<hs::ide::BuiltinInfo>,
}

/// The definition, its revision, the language's turn and the cursor.
type At = (DraftKey, u64, u64, usize);

/// What the page draws in the text beside the text's own.
#[derive(Clone, Copy, Default)]
pub(super) struct Extra<'a> {
    /// What the running game says of the lines.
    pub lines: &'a [LineMark],
    /// What the page's finder found in it.
    pub finds: &'a [Range<usize>],
}

/// The mistakes a fix is offered for in place.
const FIXED: usize = 12;

#[cfg(feature = "native")]
const STOPS: Result<(), &str> = Ok(());
#[cfg(not(feature = "native"))]
const STOPS: Result<(), &str> = Err("Not in the browser: a page can't reach a running game");

#[derive(Default)]
pub(super) struct Text {
    code: Code,
    insert: Insert,
    fixes: Option<Fixes>,
    /// The first fix of each mistake, and what they were worked out for.
    mends: Option<((DraftKey, u64, u64, usize), Vec<Option<rules_edit::Choice>>)>,
    under: Option<(At, Under)>,
    /// The call being typed, for the status bar.
    pub signature: Option<String>,
}

struct Fixes {
    key: DraftKey,
    revision: u64,
    generation: u64,
    cursor: usize,
    choices: Vec<rules_edit::Choice>,
}

/// What was asked in the text.
#[derive(Default)]
pub(super) struct Said {
    /// Cmd+Return: check it.
    pub check: bool,
    /// The name clicked with Cmd held.
    pub goes: Option<Goes>,
    /// The live level name to open.
    pub target: Option<script_names::Target>,
    /// What is wrong with it as it is now.
    pub wrong: Vec<Wrong>,
    /// Why an editor command could not run.
    pub notice: Option<String>,
    /// It has the keyboard.
    pub focused: bool,
    /// The line a stop was asked for on.
    pub stop: Option<usize>,
    /// The page's finder was asked for, with its replacement or without.
    pub find: Option<bool>,
    /// Rename what the cursor is on, and where the cursor is on the screen.
    pub rename: Option<[f32; 2]>,
}

/// Where a name goes, in words, or why nowhere.
fn describe(app: &App, l: &Loaded, e: &Entry, to: Goes) -> Result<String, String> {
    let shows = |item| l.entry(item).map_or_else(String::new, |e| format!("shows {}", e.source.name));
    let target = match to {
        Goes::Item(item) => return Ok(shows(item)),
        Goes::Link(n) => l.resolve(e.links.get(n).ok_or("the text has changed")?, app.session.scenario())?,
    };
    Ok(match target {
        Target::Item(item) => shows(item),
        Target::Placement(kind, index) => format!("selects {} {index} in the level", layout::block(kind).label),
        Target::Volume(index) => format!("selects trigger volume {index} in the level"),
        Target::Tag(_) => "opens the tag".to_owned(),
    })
}

/// The question when the level's text changed under an unsaved draft.
pub(super) fn conflict_band(ui: &Ui, area: Area, e: &Entry, d: &mut Draft) {
    let buttons = [
        ("script-keep", "Keep mine", "Keeps the text here: Save puts it over the level's"),
        ("script-take", "Take the level's", "Puts the level's text here and lets the changes go"),
    ];
    let buttons = buttons.map(|(id, words, does)| Button::new(id, words, does).beside_field());
    let hit = conflict_controls(ui, area, buttons, "The level's version of it has changed too");
    if hit[0] {
        d.keep(&e.source.source);
    } else if hit[1] {
        d.take_map(&e.source.source);
    }
}

impl Text {
    pub(super) fn draw(&mut self, ui: &Ui, app: &App, fonts: &Fonts, (l, e): (&Loaded, &Entry), d: &mut Draft, extra: Extra<'_>, height: f32) -> Said {
        let key = DraftKey::of(&l.map, e);
        let mut said = Said::default();
        crate::ui::kit::pane::window::code(ui, "##script-body", height, || said = self.editor(ui, app, fonts, (l, e, &key), d, extra));
        said
    }

    /// What the cursor is on.
    pub(super) fn under(&self) -> Option<&Under> {
        self.under.as_ref().map(|(_, under)| under)
    }

    /// Works [`Self::under`] out again when the cursor or the text moved.
    fn look(&mut self, app: &App, l: &Loaded, key: &DraftKey, d: &Draft) {
        let generation = self.code.read(app, l, key, &d.text).1.generation;
        let at = (key.clone(), d.revision, generation, d.caret.at);
        if self.under.as_ref().is_some_and(|(was, _)| *was == at) {
            return;
        }
        let (language, read) = self.code.read(app, l, key, &d.text);
        let source = language.source(&read.ahead, &d.text);
        let from = code::word_start(&d.text, d.caret.at);
        let rest = d.text[from..].find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | ';')).map_or(d.text.len(), |n| from + n);
        let call = script_steps::call_at(&d.text, d.caret.at);
        let builtin = call.as_deref().and_then(|name| language.builtin(name)).cloned();
        let under = Under { word: d.text[from..rest].to_owned(), name: source.level_name_at(d.caret.at), call, builtin };
        self.under = Some((at, under));
    }

    fn editor(&mut self, ui: &Ui, app: &App, fonts: &Fonts, (l, e, key): (&Loaded, &Entry, &DraftKey), d: &mut Draft, extra: Extra<'_>) -> Said {
        let (language, read) = self.code.read(app, l, key, &d.text);
        let language = HaloScript { language, read, app, loaded: l, entry: e };
        let mut wrong = found(app, l, e, d, &read.analysis);
        let of = (key.clone(), d.revision, read.generation, wrong.len());
        if self.mends.as_ref().is_none_or(|(was, _)| *was != of) {
            let first = |w: &Wrong| language.source(&d.text).fixes(w.from).into_iter().next().map(editor_choice);
            self.mends = Some((of, wrong.iter().take(FIXED).map(first).collect()));
        }
        let mends = self.mends.as_ref().map_or(&[][..], |(_, all)| all.as_slice());
        let keys = host_shell::words::keys("Cmd+.");
        let ids: Vec<String> = (0..mends.len()).map(|n| format!("script-fix-{n}")).collect();
        let faults: Vec<_> = wrong.iter().enumerate().map(|(n, w)| Fault {
            range: w.from..w.to,
            severity: w.severity,
            message: &w.words,
            action: mends.get(n).and_then(Option::as_ref).map(|fix| FaultAction {
                id: &ids[n],
                label: &fix.label,
                preview: &keys,
                help: "Puts it right in the text, as one step to undo",
            }),
        }).collect();
        let edit = d.caret.edit.take();
        let reveal = std::mem::take(&mut d.caret.reveal);
        let quiet = std::mem::take(&mut d.caret.quiet);
        if edit.is_some() || self.fixes.as_ref().is_some_and(|fixes| {
            fixes.key != *key || fixes.revision != d.revision || fixes.generation != read.generation
                || fixes.cursor != d.caret.at
        }) {
            self.fixes = None;
        }
        let id = format!("##script-text-{}-{}-{}", key.global, key.name, d.widget);
        let result = d.code_editor.show(ui, fonts, &id, &mut d.text, &language, View {
            cursor: (reveal && edit.is_none()).then_some(d.caret.at),
            edit,
            reveal,
            quiet,
            faults: &faults,
            fixes: self.fixes.as_ref().map_or(&[], |fixes| fixes.choices.as_slice()),
            diagnostic_stamp: read.generation,
            lines: extra.lines,
            overview: true,
            stops: Some(if key.global { Err("A global has no lines that run") } else { STOPS }),
            finder: Some(extra.finds),
            ..Default::default()
        });
        let mend = result.fault_action.and_then(|n| mends.get(n)?.clone());
        d.caret.at = result.cursor;
        if result.changed {
            d.revision += 1;
        }
        if result.changed || result.close_fixes || !result.focused
            || self.fixes.as_ref().is_some_and(|fixes| fixes.cursor != result.cursor)
        {
            self.fixes = None;
        }
        let mut no_fixes = false;
        if result.fixes {
            let choices: Vec<_> = language.source(&d.text).fixes(result.cursor)
                .into_iter().map(editor_choice).collect();
            no_fixes = choices.is_empty();
            self.fixes = (!no_fixes).then(|| Fixes {
                key: key.clone(),
                revision: d.revision,
                generation: read.generation,
                cursor: result.cursor,
                choices,
            });
        }
        let mut goes = None;
        let mut target = None;
        let mut missing_definition = false;
        if let Some(byte) = result.definition {
            target = language.level_target(&d.text, byte);
            if target.is_none() {
                goes = nav::goes(l, e, &d.text, byte);
            }
            if target.is_none() && goes.is_none() {
                if let Some(at) = language.definition(&d.text, byte) {
                    d.select(at, at);
                } else {
                    missing_definition = true;
                }
            }
        }
        if let Some(fix) = mend {
            d.apply(fix.edit);
        }
        let notice = if result.format {
            match hs::ide::format(&d.text) {
                Ok(text) if text != d.text => {
                    let at = rules_edit::byte_at(&text, rules_edit::position_at(&d.text, d.caret.at));
                    d.apply(rules_edit::Edit::to(text, at));
                    None
                }
                Ok(_) => None,
                Err(why) => Some(format!("Source could not be formatted. {why}")),
            }
        } else if missing_definition {
            Some("There is no definition here to go to".into())
        } else if no_fixes {
            Some("There are no quick fixes here".into())
        } else {
            None
        };
        if result.changed || result.format {
            let (_, read) = self.code.read(app, l, key, &d.text);
            wrong = found(app, l, e, d, &read.analysis);
        }
        self.signature = result.signature;
        self.look(app, l, key, d);
        Said {
            check: result.check,
            goes,
            target,
            wrong,
            notice,
            focused: result.focused,
            stop: result.stop,
            find: result.find,
            rename: result.rename.then_some(result.caret),
        }
    }

    /// The list of what can go in at the cursor, under the button just
    /// drawn; `pressed` opens it. A call goes in with its first argument
    /// selected.
    pub(super) fn insert(&mut self, ui: &Ui, app: &App, pressed: bool) {
        if pressed {
            self.insert = Insert::default();
            menu::open_below(ui, INSERT, false);
        }
        let Some(_list) = menu::popup(ui, INSERT) else { return };
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find what goes in", "Scripts, globals, the game's functions and the level's names").key(Bound::Own("Up, Down, Return"));
        let Self { code, insert, .. } = self;
        let mut moved = search(ui, "script-insert-find", tip, "Scripts, globals, functions and names", &mut insert.find, INSERT_W);
        if moved {
            insert.at = 0;
        }
        super::shown(app, |l, e, d| {
            let (language, ..) = code.read(app, l, &DraftKey::of(&l.map, e), &d.text);
            let all = language.insertions(l, &insert.find);
            for (key, to) in [(Key::DownArrow, insert.at + 1), (Key::UpArrow, insert.at.saturating_sub(1))] {
                if ui.is_key_pressed(key) {
                    insert.at = to.min(all.len().saturating_sub(1));
                    moved = true;
                }
            }
            let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
            let mut take = enter.then_some(insert.at);
            let rows = all.len().clamp(1, INSERT_ROWS) as f32;
            Area::here(ui, [INSERT_W, rows * size::ROW]).scroll(ui, "##script-insert-rows", |col| col.put(|_| {
                if all.is_empty() {
                    note(ui, "Nothing has that in its name");
                }
                let mut seen = ListClipper::new(all.len()).items_height(size::ROW).begin(ui);
                if moved && insert.at < all.len() {
                    seen.include_item_by_index(insert.at);
                }
                for n in seen.iter() {
                    let Some(item) = all.get(n) else { continue };
                    let hit = Row::new(&format!("script-insert-{n}"), &item.label).list().note(&item.detail).selected(n == insert.at, true).show(ui);
                    if hit.clicked || hit.opened {
                        take = Some(n);
                    }
                    if moved && n == insert.at && !ui.is_item_visible() {
                        ui.set_scroll_here_y(0.5);
                    }
                }
            }));
            if let Some(item) = take.and_then(|n| all.get(n)) {
                d.apply(code::insert(&d.text, d.caret.at, &item.snippet));
                ui.close_current_popup();
            }
        });
    }
}
