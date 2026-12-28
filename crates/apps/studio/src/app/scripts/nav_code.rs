//! Editing HaloScript in the Scripts tab (docs/apps/studio/rich-editors.md,
//! "Scripts"): the language service `h2 hs lsp` runs (`hs::ide`) over a
//! draft, with the map's other definitions declared ahead of it, and what
//! the editor makes of the answers: completions, snippets put
//! in at the cursor and the signature of the call being typed.

use hs::Item;
use hs::ide::{self, Context};
use rules::ide::{Token, TokenKind};
use std::ops::Range;

use super::Key;
use crate::app::rules_edit::{CodeOffsets, Edit, Span, byte_at, position_at, spans};
use crate::app::scripts::Loaded;

/// The most rows **Insert** lists.
const INSERTS: usize = 200;

/// What the map's scripts can be checked and completed against.
pub struct Language {
    context: Context,
}

/// One draft as the language reads it: the other definitions' headers, then
/// the draft. Positions handed in and out are the draft's own.
pub struct Source<'a> {
    language: &'a Language,
    /// The other definitions, a line each.
    ahead: &'a str,
    lines_ahead: u32,
    text: &'a str,
}

/// A problem at bytes of the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub start: usize,
    pub end: usize,
    pub line: u32,
    pub column: u32,
    pub severity: &'static str,
    pub message: String,
}

/// What a draft's colouring and problems are.
#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub spans: Vec<Span>,
    pub problems: Vec<Problem>,
}

/// One completion or insertion, with the edit taking it makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub detail: String,
    pub map_name: Option<script_names::Name>,
    pub secondary: Option<String>,
    pub replacement: Option<Range<usize>>,
    /// Markdown.
    pub doc: String,
    pub edit: Edit,
}

/// The list at the caret.
#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub choices: Vec<Choice>,
    pub selected: usize,
    /// Opened by Ctrl+Space: stays open with nothing typed.
    pub manual: bool,
}

impl Menu {
    pub fn step(&mut self, by: i32) {
        let n = self.choices.len() as i32;
        if n > 0 {
            self.selected = (self.selected as i32 + by).rem_euclid(n) as usize;
        }
    }
}

/// Something **Insert** can put in: a call, a script, a global or a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insertion {
    pub label: String,
    pub detail: String,
    pub snippet: String,
}

impl Language {
    pub fn new(context: Context) -> Self {
        Self { context }
    }

    /// The headers of every definition but `editing`, a line each, so a
    /// draft's calls of them and uses of their globals resolve.
    pub fn declarations(&self, l: &Loaded, editing: &Key) -> String {
        let mut out = String::new();
        for e in &l.entries {
            if Key::of(&l.map, e) == *editing {
                continue;
            }
            let name = &e.source.name;
            let line = match e.source.item {
                Item::Global(_) => format!("(global {} {name} 0)\n", e.type_name),
                Item::Script(_) if self.context.typed_kinds.contains(&e.kind) => {
                    format!("(script {} {} {name} 0)\n", e.kind, e.type_name)
                }
                Item::Script(_) => format!("(script {} {name} 0)\n", e.kind),
            };
            out.push_str(&line);
        }
        out
    }

    /// What is known of the game's function `name`.
    pub fn builtin(&self, name: &str) -> Option<&ide::BuiltinInfo> {
        self.context.builtins.iter().find(|b| b.name.as_deref() == Some(name))
    }

    /// `text` with `ahead` (whole lines) declared before it.
    pub fn source<'a>(&'a self, ahead: &'a str, text: &'a str) -> Source<'a> {
        Source {
            language: self,
            ahead,
            lines_ahead: ahead.matches('\n').count() as u32,
            text,
        }
    }

    /// Everything **Insert** offers that holds `query`, any case, names
    /// that start with it first.
    pub fn insertions(&self, l: &Loaded, query: &str) -> Vec<Insertion> {
        let want = query.trim().to_lowercase();
        let mut out = Vec::new();
        let mut push = |label: &str, detail: String, snippet: String| {
            if label.to_lowercase().contains(&want) {
                out.push(Insertion {
                    label: label.to_owned(),
                    detail,
                    snippet,
                });
            }
        };
        for e in &l.entries {
            let name = &e.source.name;
            match e.source.item {
                Item::Script(_) => push(name, format!("{} script", e.kind), format!("({name})")),
                Item::Global(_) => push(name, format!("global {}", e.type_name), name.clone()),
            }
        }
        for b in self.context.builtins.iter().filter(|b| b.name.is_some()) {
            push(
                &b.label(),
                format!("{} -> {}", b.call_form(), b.returns),
                b.call_form(),
            );
        }
        for g in &self.context.external_globals {
            push(
                &g.name,
                format!("game global {}", g.type_name),
                g.name.clone(),
            );
        }
        for (kind, names) in &self.context.names {
            for n in names {
                if self.context.name_index.as_ref().is_none_or(|index| !index.has_kind(ide::name_key(kind))) {
                    push(n, kind.clone(), n.clone());
                }
            }
        }
        if let Some(index) = &self.context.name_index {
            let mut seen = std::collections::BTreeSet::new();
            for (kind, _) in index.groups().filter(|(kind, _)| !kind.starts_with("rules:")) {
                for row in index.search(kind, &want, &[], INSERTS) {
                    if seen.insert((&row.name, &row.kind)) {
                        push(&row.name, row.detail.clone(), ide::spell_name(&row.name).into_owned());
                    }
                }
            }
        }
        out.sort_by_key(|i| !i.label.to_lowercase().starts_with(&want));
        out.truncate(INSERTS);
        out
    }
}

impl Source<'_> {
    fn whole(&self) -> String {
        format!("{}{}", self.ahead, self.text)
    }

    fn position(&self, byte: usize) -> ide::Position {
        let p = position_at(self.text, byte);
        ide::Position::new(p.line + self.lines_ahead, p.character)
    }

    /// The byte of the draft at `p`; `None` for a place ahead of it.
    fn draft_position(&self, p: ide::Position) -> Option<rules::ide::Position> {
        Some(rules::ide::Position::new(p.line.checked_sub(self.lines_ahead)?, p.character))
    }

    /// The draft's colours and problems.
    pub fn analyse(&self) -> Analysis {
        let whole = self.whole();
        let spans = self.colours(&whole);
        let offsets = CodeOffsets::new(self.text);
        let problems = ide::diagnostics(&whole, &self.language.context)
            .into_iter()
            .filter_map(|d| {
                let start = offsets.byte(self.draft_position(d.range.start)?);
                let end = offsets.byte(self.draft_position(d.range.end)?).max(start);
                let at = offsets.position(start);
                Some(Problem {
                    start,
                    end,
                    line: at.line + 1,
                    column: at.character + 1,
                    severity: if d.severity == ide::severity::ERROR {
                        "error"
                    } else {
                        "warning"
                    },
                    message: d.message,
                })
            })
            .collect();
        Analysis { spans, problems }
    }

    pub fn spans(&self) -> Vec<Span> {
        self.colours(&self.whole())
    }

    fn colours(&self, whole: &str) -> Vec<Span> {
        let ahead = self.lines_ahead;
        let tokens: Vec<Token> = ide::semantic_tokens(whole, &self.language.context)
            .into_iter()
            .filter(|t| t.line >= ahead)
            .map(|t| Token {
                line: t.line - ahead,
                start: t.start,
                len: t.len,
                kind: colour(t.kind),
            })
            .collect();
        spans(self.text, &tokens)
    }

    /// The completions at `cursor`, each replacing the word typed so far.
    pub fn completions(&self, cursor: usize) -> Vec<Choice> {
        self.choices(cursor, false)
    }

    fn choices(&self, cursor: usize, related: bool) -> Vec<Choice> {
        let from = word_start(self.text, cursor);
        let offsets = CodeOffsets::new(self.text);
        let byte = |p| self.draft_position(p).map(|p| offsets.byte(p));
        let complete = if related { ide::completion_menu } else { ide::complete };
        complete(&self.whole(), self.position(cursor), &self.language.context)
            .into_iter()
            .map(|c| {
                let (from, to, put) = c.text_edit.as_ref()
                    .and_then(|edit| Some((byte(edit.range.start)?, byte(edit.range.end)?, edit.new_text.as_str())))
                    .unwrap_or((from, cursor, &c.label));
                let text = format!("{}{}{}", &self.text[..from], put, &self.text[to..]);
                Choice {
                    edit: Edit::to(text, from + put.len()),
                    detail: c.detail.unwrap_or_default(),
                    map_name: c.map_name,
                    secondary: c.secondary,
                    replacement: Some(from..to),
                    doc: c.documentation.map(|d| d.value).unwrap_or_default(),
                    label: c.label,
                }
            })
            .collect()
    }

    pub fn level_name_at(&self, byte: usize) -> Option<script_names::Name> {
        ide::map_name_at(&self.whole(), self.position(byte), &self.language.context)
    }

    /// The places that name the script (or, `global`, the global) `old`,
    /// each with `new` in it.
    pub fn definition_named(&self, global: bool, old: &str, new: &str) -> Vec<(Range<usize>, String)> {
        let offsets = CodeOffsets::new(self.text);
        let byte = |p| self.draft_position(p).map(|p| offsets.byte(p));
        ide::rename_definition(&self.whole(), &self.language.context, global, old, new).into_iter()
            .filter_map(|edit| Some((byte(edit.range.start)?..byte(edit.range.end)?, edit.new_text)))
            .collect()
    }

    pub fn fixes(&self, cursor: usize) -> Vec<Choice> {
        let position = self.position(cursor);
        let offsets = CodeOffsets::new(self.text);
        ide::actions(&self.whole(), ide::Range { start: position, end: position }, &self.language.context)
            .into_iter()
            .filter_map(|action| {
                let edit = action.edits.first()?;
                let start = offsets.byte(self.draft_position(edit.range.start)?);
                let end = offsets.byte(self.draft_position(edit.range.end)?);
                let text = format!("{}{}{}", &self.text[..start], edit.new_text, &self.text[end..]);
                Some(Choice {
                    label: action.title,
                    detail: String::new(),
                    map_name: None,
                    secondary: None,
                    replacement: Some(start..end),
                    doc: action.diagnostic.message,
                    edit: Edit::to(text, start + edit.new_text.len()),
                })
            })
            .collect()
    }

    /// The list to show after `typed` was typed (`None`: the cursor moved
    /// or text went), given the one showing.
    pub fn menu(&self, cursor: usize, typed: Option<char>, showing: Option<&Menu>) -> Option<Menu> {
        let manual = showing.is_some_and(|m| m.manual);
        match typed {
            Some(c) if c == ')' || c.is_whitespace() => return None,
            Some(c) if c != '(' && !in_word(c) => return None,
            None if showing.is_none() => return None,
            _ => {}
        }
        self.open(cursor, manual)
    }

    /// The list at `cursor`; without `manual` (Ctrl+Space), only with a
    /// word or a `(` behind it, and not when the word is already the pick.
    pub fn open(&self, cursor: usize, manual: bool) -> Option<Menu> {
        let from = word_start(self.text, cursor);
        let word = &self.text[from..cursor];
        if !manual && word.is_empty() && !self.text[..cursor].ends_with('(') {
            return None;
        }
        let choices = self.choices(cursor, true);
        let done = choices.len() == 1 && choices[0].label == word;
        (!choices.is_empty() && !(done && !manual)).then_some(Menu {
            choices,
            selected: 0,
            manual,
        })
    }

    /// What the language says of the name at `byte`, in Markdown.
    pub fn hover(&self, byte: usize) -> Option<String> {
        ide::hover(&self.whole(), self.position(byte), &self.language.context)
            .map(|h| h.contents.value)
    }

    pub fn definition(&self, byte: usize) -> Option<usize> {
        ide::definition(&self.whole(), self.position(byte), &self.language.context)
            .into_iter().find_map(|r| self.draft_position(r.start).map(|pos| byte_at(self.text, pos)))
    }

    pub fn uses(&self, byte: usize) -> Vec<Range<usize>> {
        let offsets = CodeOffsets::new(self.text);
        ide::references(&self.whole(), self.position(byte), &self.language.context, true)
            .into_iter().filter_map(|r| {
                let from = offsets.byte(self.draft_position(r.start)?);
                Some(from..offsets.byte(self.draft_position(r.end)?).max(from))
            }).collect()
    }

    /// The call around `cursor` and which argument it is at.
    pub fn signature(&self, cursor: usize) -> Option<String> {
        let help =
            ide::signature_help(&self.whole(), self.position(cursor), &self.language.context)?;
        let at = help.active_parameter as usize;
        let label = help.signature.label;
        match help.signature.parameters.get(at) {
            Some(&[a, b]) => {
                let units: Vec<u16> = label.encode_utf16().collect();
                let name = String::from_utf16_lossy(units.get(a as usize..b as usize)?);
                Some(format!("{label}  \u{b7}  argument {}: {name}", at + 1))
            }
            None => Some(label),
        }
    }
}

fn colour(kind: ide::TokenKind) -> TokenKind {
    use ide::TokenKind as K;
    match kind {
        K::Keyword | K::Macro => TokenKind::Keyword,
        K::Type => TokenKind::Type,
        K::Function => TokenKind::Function,
        K::Method => TokenKind::Api,
        K::Variable => TokenKind::Variable,
        K::Parameter => TokenKind::Parameter,
        K::EnumMember => TokenKind::EnumMember,
        K::String => TokenKind::String,
        K::Number => TokenKind::Number,
        K::Comment => TokenKind::Comment,
    }
}

fn in_word(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '(' | ')' | '"' | ';' | '\'')
}

/// Where the word that ends at `cursor` starts.
pub fn word_start(text: &str, cursor: usize) -> usize {
    text[..cursor]
        .char_indices()
        .rev()
        .take_while(|(_, c)| in_word(*c))
        .last()
        .map_or(cursor, |(i, _)| i)
}

/// `snippet` put in at `cursor`, replacing the word typed so far, with its
/// first `<placeholder>` selected. A call put after a `(` already typed
/// does not add its own.
pub fn insert(text: &str, cursor: usize, snippet: &str) -> Edit {
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let from = word_start(text, cursor);
    let (before, after) = (&text[..from], &text[cursor..]);
    let mut put = snippet.to_owned();
    if snippet.starts_with('(') && before.ends_with('(') {
        put.remove(0);
        if after.starts_with(')') {
            put.pop();
        }
    } else if before
        .chars()
        .last()
        .is_some_and(|c| !c.is_whitespace() && c != '(')
    {
        put.insert(0, ' ');
    }
    let select = put.find('<').and_then(|a| {
        let b = put[a..].find('>')?;
        Some((from + a, from + a + b + 1))
    });
    let end = from + put.len();
    Edit {
        text: format!("{before}{put}{after}"),
        cursor: select.map_or(end, |s| s.1),
        select,
    }
}

#[cfg(test)]
#[path = "nav_code_tests.rs"]
mod tests;
