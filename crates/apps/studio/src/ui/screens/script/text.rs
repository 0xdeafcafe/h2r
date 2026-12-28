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
use crate::app::{App, external, rules_edit};
use crate::theme::Fonts;
use crate::ui::kit::button::Button;
use crate::ui::kit::code::{Fault, View};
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
        if self.stamp != stamp || self.language.is_none() {
            self.stamp = stamp;
            self.language = Some(Language::new(external::context(l, app.session.scenario())));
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

    fn completions_from(text: &str, byte: usize, choices: Vec<code::Choice>) -> Vec<Completion> {
        let from = code::word_start(text, byte);
        choices.into_iter().map(|choice| rules_edit::code_completion(
            text,
            from..byte,
            rules_edit::Choice { label: choice.label, detail: choice.detail, doc: choice.doc, edit: choice.edit },
        )).collect()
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
        let link = nav::goes(self.loaded, self.entry, text, byte)
            .and_then(|to| describe(self.app, self.loaded, self.entry, to).ok())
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
        nav::goes(self.loaded, self.entry, text, byte).is_some() || self.definition(text, byte).is_some()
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

#[derive(Default)]
pub(super) struct Text {
    code: Code,
    insert: Insert,
    /// The call being typed, for the status bar.
    pub signature: Option<String>,
}

/// What was asked in the text.
#[derive(Default)]
pub(super) struct Said {
    /// Cmd+Return: check it.
    pub check: bool,
    /// The name clicked with Cmd held.
    pub goes: Option<Goes>,
    /// What is wrong with it as it is now.
    pub wrong: Vec<Wrong>,
    /// Why an editor command could not run.
    pub notice: Option<String>,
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
    pub(super) fn draw(&mut self, ui: &Ui, app: &App, fonts: &Fonts, (l, e): (&Loaded, &Entry), d: &mut Draft, height: f32) -> Said {
        let key = DraftKey::of(&l.map, e);
        let mut said = Said::default();
        crate::ui::kit::pane::window::code(ui, "##script-body", height, || said = self.editor(ui, app, fonts, (l, e, &key), d));
        said
    }

    fn editor(&mut self, ui: &Ui, app: &App, fonts: &Fonts, (l, e, key): (&Loaded, &Entry, &DraftKey), d: &mut Draft) -> Said {
        let (language, read) = self.code.read(app, l, key, &d.text);
        let language = HaloScript { language, read, app, loaded: l, entry: e };
        let mut wrong = found(app, l, e, d, &read.analysis);
        let faults: Vec<_> = wrong.iter().map(|w| Fault {
            range: w.from..w.to,
            severity: w.severity,
            message: &w.words,
            action: None,
        }).collect();
        let edit = d.caret.edit.take();
        let reveal = std::mem::take(&mut d.caret.reveal);
        let id = format!("##script-text-{}-{}-{}", key.global, key.name, d.widget);
        let result = d.code_editor.show(ui, fonts, &id, &mut d.text, &language, View {
            cursor: (reveal && edit.is_none()).then_some(d.caret.at),
            edit,
            reveal,
            faults: &faults,
            diagnostic_stamp: read.generation,
            ..Default::default()
        });
        d.caret.at = result.cursor;
        if result.changed {
            d.revision += 1;
        }
        let mut goes = None;
        let mut missing_definition = false;
        if let Some(byte) = result.definition {
            goes = nav::goes(l, e, &d.text, byte);
            if goes.is_none() {
                if let Some(at) = language.definition(&d.text, byte) {
                    d.select(at, at);
                } else {
                    missing_definition = true;
                }
            }
        }
        let notice = if result.rename {
            Some("Renaming a definition requires updating the level's script table and its callers".into())
        } else if result.format {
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
        } else {
            None
        };
        if result.changed || result.format {
            let (_, read) = self.code.read(app, l, key, &d.text);
            wrong = found(app, l, e, d, &read.analysis);
        }
        self.signature = result.signature;
        Said { check: result.check, goes, wrong, notice }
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
