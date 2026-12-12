//! Editing HaloScript in the Scripts tab (docs/apps/studio/rich-editors.md,
//! "Scripts"): the language service `h2 hs lsp` runs (`hs::ide`) over a
//! draft, with the map's other definitions declared ahead of it, and what
//! the editor makes of the answers: colour runs, completions, snippets put
//! in at the cursor and the signature of the call being typed.

use hs::Item;
use hs::ide::{self, Context};
use rules::ide::{Token, TokenKind};

use super::Key;
use crate::app::rules_edit::{Edit, Span, byte_at, position_at, spans};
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

    /// `text` with `ahead` (whole lines) declared before it.
    pub fn source<'a>(&'a self, ahead: &'a str, text: &'a str) -> Source<'a> {
        Source {
            language: self,
            ahead,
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
                format!("{} \u{2192} {}", b.call_form(), b.returns),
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
                push(n, kind.clone(), n.clone());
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

    fn lines_ahead(&self) -> u32 {
        self.ahead.matches('\n').count() as u32
    }

    fn position(&self, byte: usize) -> ide::Position {
        let p = position_at(self.text, byte);
        ide::Position::new(p.line + self.lines_ahead(), p.character)
    }

    /// The byte of the draft at `p`; `None` for a place ahead of it.
    fn byte(&self, p: ide::Position) -> Option<usize> {
        let line = p.line.checked_sub(self.lines_ahead())?;
        Some(byte_at(
            self.text,
            rules::ide::Position {
                line,
                character: p.character,
            },
        ))
    }

    /// The draft's colours and problems.
    pub fn analyse(&self) -> Analysis {
        let whole = self.whole();
        let ahead = self.lines_ahead();
        let tokens: Vec<Token> = ide::semantic_tokens(&whole, &self.language.context)
            .into_iter()
            .filter(|t| t.line >= ahead)
            .map(|t| Token {
                line: t.line - ahead,
                start: t.start,
                len: t.len,
                kind: colour(t.kind),
            })
            .collect();
        let problems = ide::diagnostics(&whole, &self.language.context)
            .into_iter()
            .filter_map(|d| {
                let start = self.byte(d.range.start)?;
                let end = self.byte(d.range.end)?.max(start);
                let at = position_at(self.text, start);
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
        Analysis {
            spans: spans(self.text, &tokens),
            problems,
        }
    }

    /// The completions at `cursor`, each replacing the word typed so far.
    pub fn completions(&self, cursor: usize) -> Vec<Choice> {
        let from = word_start(self.text, cursor);
        ide::complete(&self.whole(), self.position(cursor), &self.language.context)
            .into_iter()
            .map(|c| {
                let text = format!("{}{}{}", &self.text[..from], c.label, &self.text[cursor..]);
                Choice {
                    edit: Edit::to(text, from + c.label.len()),
                    detail: c.detail.unwrap_or_default(),
                    doc: c.documentation.map(|d| d.value).unwrap_or_default(),
                    label: c.label,
                }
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
        let choices = self.completions(cursor);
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

/// A piece of one line of the read-only source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    /// The index of the link it is.
    pub link: Option<usize>,
    pub colour: Option<TokenKind>,
}

/// The line at bytes `line` cut into its links, its coloured tokens and the
/// text between. `links` are (start, end) in the whole text and `spans` the
/// line's own (offsets within it), both in order.
pub fn runs(line: (usize, usize), links: &[(usize, usize)], spans: &[Span]) -> Vec<Run> {
    let (from, to) = line;
    let mut marks: Vec<(usize, usize, Option<usize>, Option<TokenKind>)> = links
        .iter()
        .enumerate()
        .filter(|(_, l)| l.0 >= from && l.1 <= to && l.0 < l.1)
        .map(|(i, l)| (l.0, l.1, Some(i), None))
        .collect();
    for s in spans {
        let (a, b) = (from + s.start, (from + s.end).min(to));
        // A link covers its token.
        if a < b && !marks.iter().any(|m| m.2.is_some() && a < m.1 && m.0 < b) {
            marks.push((a, b, None, Some(s.kind)));
        }
    }
    marks.sort_by_key(|m| m.0);
    let mut out = Vec::new();
    let mut at = from;
    for (start, end, link, colour) in marks {
        if start < at {
            continue;
        }
        if start > at {
            out.push(Run {
                start: at,
                end: start,
                link: None,
                colour: None,
            });
        }
        out.push(Run {
            start,
            end,
            link,
            colour,
        });
        at = end;
    }
    if at < to {
        out.push(Run {
            start: at,
            end: to,
            link: None,
            colour: None,
        });
    }
    out
}

#[cfg(test)]
#[path = "nav_code_tests.rs"]
mod tests;
