        map_names::completions(m, off, names, related).unwrap_or_else(|| {
            let mut rows = complete::complete(m, off, tags::stock());
            if related {
                map_names::also(m, off, names, &mut rows);
            }
            rows
        })//! Language intelligence for the rules language: diagnostics with their
//! fixes, code actions, completion, hover, signature help, definitions,
//! references, highlights, rename, semantic tokens, the outline, folding
//! ranges and a formatter (whole or by range).
//!
//! Pure over source text, like the rest of the crate: Live's
//! `POST /v1/game-types/ide`, `h2 rules lsp` and the web editor share it.
//! Positions are the Language Server Protocol's: a 0-based line and a
//! UTF-16 `character`, and the result types serialize with LSP field names.
//! Every feature tolerates broken source: the lexer and parser recover
//! (`lex::lex_tolerant`, `parse::parse_recovering`) and the features work
//! from what parsed. Types, labels and diagnostics are the checker's
//! (`lang::check::Checked`), read once per request in `model`. See
//! `docs/formats/rules/rules-engine.md`, "Tooling", and
//! `docs/formats/rules/rules-language-types.md`, "Diagnostics and the editor".

use script_names::{Index, Name};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

mod complete;
mod tags;
pub use tags::TagCatalog;
mod fix;
mod fold;
mod format;
mod hints;
mod info;
mod map_names;
mod model;
pub(crate) mod scan;
#[cfg(test)]
mod tests;

pub use format::{format, format_range};

pub use hints::{CodeLens, InlayHint, LensCommand, PARAMETER_HINT, command as lens_command};

/// A place in the source: a 0-based line and a UTF-16 column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

impl Position {
    pub fn new(line: u32, character: u32) -> Position {
        Position { line, character }
    }
}

/// A half-open span of the source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// Markdown text, as LSP's `MarkupContent`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Markup {
    /// Always `"markdown"`.
    pub kind: &'static str,
    pub value: String,
}

impl Markup {
    pub fn markdown(value: impl Into<String>) -> Markup {
        Markup {
            kind: "markdown",
            value: value.into(),
        }
    }
}

/// LSP's `DiagnosticSeverity`.
pub mod severity {
    pub const ERROR: u8 = 1;
    pub const WARNING: u8 = 2;
    pub const INFORMATION: u8 = 3;
    pub const HINT: u8 = 4;
}

/// A text replacement: LSP's `TextEdit`. An insertion has an empty
/// range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

/// A fix of a diagnostic: the edits that remove it, and what they do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fix {
    /// "Change to `barrier`", "Declare label `barier`".
    pub title: String,
    /// In source order; none overlaps another.
    pub edits: Vec<TextEdit>,
}

/// A problem in the source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub range: Range,
    /// A [`severity`] number.
    pub severity: u8,
    pub message: String,
    /// The checker's stable code (`label.unknown`, `null.use`, `syntax`,
    /// `limit`: `crate::Diagnostic::code`), or the editor's own: `verify`
    /// (a refusal, the tick budget or the IR size, about the whole
    /// script), `unused` or `unhostable`.
    pub code: &'static str,
    /// Always `"rules"`.
    pub source: &'static str,
    /// The fixes the editor offers, the likeliest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<Fix>,
}

/// A fix offered at a range: LSP's `CodeAction` of kind `quickfix`,
/// without the document's URI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeAction {
    pub title: String,
    /// Always `"quickfix"`.
    pub kind: &'static str,
    /// The diagnostic it fixes, without its fixes.
    pub diagnostic: Diagnostic,
    pub edits: Vec<TextEdit>,
}

/// LSP's `CompletionItemKind` numbers this module uses.
pub mod kind {
    pub const FUNCTION: u8 = 3;
    pub const FIELD: u8 = 5;
    pub const VARIABLE: u8 = 6;
    pub const MODULE: u8 = 9;
    pub const PROPERTY: u8 = 10;
    pub const VALUE: u8 = 12;
    pub const ENUM: u8 = 13;
    pub const KEYWORD: u8 = 14;
    pub const SNIPPET: u8 = 15;
    pub const ENUM_MEMBER: u8 = 20;
    pub const CONSTANT: u8 = 21;
    pub const STRUCT: u8 = 22;
    pub const EVENT: u8 = 23;
    pub const TYPE_PARAMETER: u8 = 25;
}

/// LSP's `InsertTextFormat`.
pub const PLAIN_TEXT: u8 = 1;
pub const SNIPPET: u8 = 2;

/// One completion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionItem {
    pub label: String,
    /// A [`kind`] number.
    pub kind: u8,
    pub detail: String,
    pub documentation: Markup,
    pub insert_text: String,
    /// [`PLAIN_TEXT`] or [`SNIPPET`].
    pub insert_text_format: u8,
    /// The item's place in the list as text that sorts: the list is
    /// ranked (what the place wants first), so a client keeps its order.
    pub sort_text: String,
    /// Studio's kind and navigation data for a name supplied by the level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_name: Option<Name>,
    #[serde(skip)]
    pub secondary: Option<String>,
    /// The complete token to replace when the caret is within a level name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_edit: Option<TextEdit>,
}

/// What hovering a place shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub markdown: String,
    /// The token hovered.
    pub range: Range,
}

/// LSP's `Hover`: `{contents: {kind, value}, range}`.
impl Serialize for Hover {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Hover", 2)?;
        st.serialize_field("contents", &Markup::markdown(self.markdown.clone()))?;
        st.serialize_field("range", &self.range)?;
        st.end()
    }
}

/// A parameter of a signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Parameter {
    pub label: String,
    /// Where `label` sits in the signature's label, in UTF-16 units, for
    /// LSP's label offsets.
    #[serde(skip)]
    pub offsets: [u32; 2],
}

/// One signature of a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Signature {
    pub label: String,
    pub documentation: Markup,
    pub parameters: Vec<Parameter>,
}

/// The call around a place and the argument the place is in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureHelp {
    pub signatures: Vec<Signature>,
    pub active_signature: u32,
    pub active_parameter: u32,
}

/// A span of the same document (LSP's `Location` without the URI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Location {
    pub range: Range,
}

/// A semantic token type; its index in [`LEGEND`] is its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TokenKind {
    Keyword,
    Event,
    Function,
    Api,
    Variable,
    Parameter,
    Enum,
    EnumMember,
    Type,
    Number,
    String,
    Comment,
    Operator,
    Label,
    Capability,
}

/// The semantic token legend, by [`TokenKind`] index. `api`, `label` and
/// `capability` are this language's own; the rest are LSP's standard
/// names.
pub const LEGEND: [&str; 15] = [
    "keyword",
    "event",
    "function",
    "api",
    "variable",
    "parameter",
    "enum",
    "enumMember",
    "type",
    "number",
    "string",
    "comment",
    "operator",
    "label",
    "capability",
];

impl TokenKind {
    pub fn index(self) -> u32 {
        self as u32
    }

    pub fn name(self) -> &'static str {
        LEGEND[self as usize]
    }
}

/// A classified token: a line, a UTF-16 start and length, one line long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub line: u32,
    pub start: u32,
    pub len: u32,
    pub kind: TokenKind,
}

/// `{line, start, length, type, typeName}`: `type` is the legend index.
impl Serialize for Token {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Token", 5)?;
        st.serialize_field("line", &self.line)?;
        st.serialize_field("start", &self.start)?;
        st.serialize_field("length", &self.len)?;
        st.serialize_field("type", &self.kind.index())?;
        st.serialize_field("typeName", self.kind.name())?;
        st.end()
    }
}

/// LSP's `SymbolKind` numbers this module uses.
pub mod symbol_kind {
    pub const MODULE: u8 = 2;
    pub const NAMESPACE: u8 = 3;
    pub const PROPERTY: u8 = 7;
    pub const FIELD: u8 = 8;
    pub const ENUM: u8 = 10;
    pub const FUNCTION: u8 = 12;
    pub const VARIABLE: u8 = 13;
    pub const CONSTANT: u8 = 14;
    pub const ARRAY: u8 = 18;
    pub const OBJECT: u8 = 19;
    pub const ENUM_MEMBER: u8 = 22;
    pub const STRUCT: u8 = 23;
    pub const EVENT: u8 = 24;
}

/// An entry of the document outline (LSP's `DocumentSymbol`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Symbol {
    pub name: String,
    pub detail: String,
    /// A [`symbol_kind`] number.
    pub kind: u8,
    pub range: Range,
    pub selection_range: Range,
    pub children: Vec<Symbol>,
}

/// LSP's `DocumentHighlightKind` numbers this module uses.
pub mod highlight_kind {
    pub const READ: u8 = 2;
    pub const WRITE: u8 = 3;
}

/// A use of the name at a place, in the same document: LSP's
/// `DocumentHighlight`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Highlight {
    pub range: Range,
    /// A [`highlight_kind`] number: [`highlight_kind::WRITE`] for the
    /// declaration and an assignment, [`highlight_kind::READ`] otherwise.
    pub kind: u8,
}

/// What a rename at a place would rename: LSP's `prepareRename` answer
/// `{range, placeholder}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PrepareRename {
    /// The name under the place.
    pub range: Range,
    /// The name as declared.
    pub placeholder: String,
}

/// LSP's `FoldingRangeKind` names.
pub mod fold_kind {
    pub const COMMENT: &str = "comment";
    pub const REGION: &str = "region";
}

/// A span of whole lines an editor can fold: LSP's `FoldingRange`. The
/// start line stays visible; the lines after it, through `end_line`,
/// fold away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldingRange {
    pub start_line: u32,
    pub end_line: u32,
    /// A [`fold_kind`] name, or none for a bracketed block.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
}

/// The byte offset in `src` of an LSP position (UTF-16 columns); past
/// the end of a line is its end, past the last line the end of `src`.
/// The language server applies incremental changes with it.
pub fn offset(src: &str, pos: Position) -> usize {
    model::LineIndex::new(src).offset(pos)
}

/// Reads `src` once and hands the analysis to `f`.
fn with<R>(src: &str, f: impl FnOnce(&model::Model) -> R) -> R {
    let parsed = model::read(src);
    let m = model::analyze(src, &parsed);
    f(&m)
}

/// Every problem: syntax errors (all of them, from the recovering
/// parser), or, when the source parses, every diagnostic of the checker
/// (as `crate::diagnose` gives them: errors and warnings, each with its
/// code), then the verifier's, budget and size problems; warnings for a
/// `let`, a set member or a `fn` never used; and a note at each call of
/// an entry no host can make yet. Each carries the fixes the editor
/// offers.
pub fn diagnostics(src: &str) -> Vec<Diagnostic> {
    with(src, info::diagnostics)
}

/// The script's diagnostics and missing names from the open level.
pub fn diagnostics_with_names(src: &str, names: &Index) -> Vec<Diagnostic> {
    with(src, |m| map_names::diagnostics(m, names))
}

/// [`diagnostics`] of a script of several files: `src` is the root, named
/// `root`, and `read` gives another file's text by name for each `use`
/// (`crate::lang::modules`). The files are read as the one text the
/// checker sees. A problem in the root keeps its place and its fixes. A
/// problem in a module is on the root's `use` line that read the module
/// in, its message starting `file:line:column:`, with no fix. A script
/// with no `use` is [`diagnostics`].
pub fn diagnostics_with_files(src: &str, root: &str, read: &dyn Fn(&str) -> Option<String>) -> Vec<Diagnostic> {
    use crate::lang::modules::{self, Expanded};
    if !modules::mentions_use(src) {
        return diagnostics(src);
    }
    let li = model::LineIndex::new(src);
    let line_range = |root_line: u32| {
        let l = root_line.max(1) as usize - 1;
        li.range(li.line_start(l), li.line_end(l))
    };
    let x = match modules::expand(root, src, read) {
        Ok(x) => x,
        Err(errors) => {
            return errors
                .into_iter()
                .map(|e| {
                    let message = if e.file == root {
                        e.message
                    } else {
                        format!("{}:{}:{}: {}", e.file, e.pos.line, e.pos.col, e.message)
                    };
                    info::diag(line_range(e.root_line), severity::ERROR, message, e.code)
                })
                .collect();
        }
    };
    // A place of the expanded text, as the root file's, when it is there.
    let home = |x: &Expanded, p: Position| -> Option<Position> {
        let o = x.origin(p.line + 1).filter(|o| o.file == 0)?;
        Some(Position::new(o.line - 1, p.character))
    };
    let mut out = Vec::new();
    for mut d in diagnostics(&x.src) {
        let Some(o) = x.origin(d.range.start.line + 1) else {
            out.push(d);
            continue;
        };
        if o.file != 0 {
            d.message = format!("{}:{}:{}: {}", x.file_name(o), o.line, d.range.start.character + 1, d.message);
            d.range = line_range(o.root_line);
            d.fixes.clear();
            out.push(d);
            continue;
        }
        let start = Position::new(o.line - 1, d.range.start.character);
        d.range.end = home(&x, d.range.end).unwrap_or(start);
        d.range.start = start;
        d.fixes.retain_mut(|f| {
            f.edits.iter_mut().all(|e| match (home(&x, e.range.start), home(&x, e.range.end)) {
                (Some(s), Some(en)) => {
                    e.range = Range { start: s, end: en };
                    true
                }
                _ => false,
            })
        });
        out.push(d);
    }
    out
}

/// The fixes of every diagnostic whose range meets `range`, in the
/// diagnostics' order (LSP's `textDocument/codeAction`).
pub fn actions(src: &str, range: Range) -> Vec<CodeAction> {
    with(src, |m| fix::actions(m, range))
}

/// Quick fixes, including replacements for missing level names.
pub fn actions_with_names(src: &str, range: Range, names: &Index) -> Vec<CodeAction> {
    fix::actions_from(diagnostics_with_names(src, names), range)
}

/// Keep the script's local label names and repoint declarations that name
/// the renamed thing in the level.
pub fn rename_level_label(src: &str, old: &str, new: &str, class: crate::labels::Class) -> Vec<TextEdit> {
    with(src, |m| map_names::rename_label(m, old, new, class))
}

/// Repoint calls to `level_squad` when the level renames that squad.
pub fn rename_level_squad(src: &str, old: &str, new: &str) -> Vec<TextEdit> {
    with(src, |m| map_names::rename_squad(m, old, new))
}

/// The edits that rename the name at `pos` and every use of it. A label
/// keeps its map text: renaming `goal` to `finish` writes `label finish:
/// zone = "goal"`. An error says why the rename is refused: nothing to
/// rename there, a name that is not an identifier or is a keyword, or a
/// name the script declares already.
pub fn rename(src: &str, pos: Position, new_name: &str) -> Result<Vec<TextEdit>, String> {
    with(src, |m| fix::rename(m, m.li.offset(pos), new_name))
}

/// The completions at `pos`, by context, ranked: declarations at the top
/// level, event names after `on`, capabilities after `requires`, game types
/// after `type` and `uses`, types after `:`, label kinds and requirements on a
/// `label` line, fields after `.`, labels after `is`, and in a body names,
/// API entries and statements, those of the type the place wants first.
pub fn complete(src: &str, pos: Position) -> Vec<CompletionItem> {
    complete_with(src, pos, tags::stock())
}

/// [`complete`] with the client's tags: inside a string literal where a
/// `tag`, `weapon`, `sound` or `music` is wanted (a call argument, or the default of
/// a `T: weapon` option, var or const), the catalog's paths. A `weapon`
/// place gets the weapons, a `tag` place the weapons then the objects, a
/// `sound` place the sounds. Each item's `insert_text` is the whole path
/// and replaces the string's contents: the client replaces from just after
/// the opening quote to the caret.
pub fn complete_with(src: &str, pos: Position, catalog: &TagCatalog) -> Vec<CompletionItem> {
    with(src, |m| complete::complete(m, m.li.offset(pos), catalog))
}

/// Complete using the open level's label, asset and text names.
pub fn complete_with_names(src: &str, pos: Position, names: &Index) -> Vec<CompletionItem> {
    complete_in_level(src, pos, names, false)
}

/// Typed completions followed by other matching level names.
pub fn level_completion_menu(src: &str, pos: Position, names: &Index) -> Vec<CompletionItem> {
    complete_in_level(src, pos, names, true)
}

fn complete_in_level(src: &str, pos: Position, names: &Index, related: bool) -> Vec<CompletionItem> {
    with(src, |m| {
        let off = m.li.offset(pos);
        if m.all.iter().any(|t| t.k == scan::K::Comment && t.s < off && off <= t.e) {
            return Vec::new();
        }
        map_names::completions(m, off, names, related)
            .unwrap_or_else(|| complete::complete(m, off, tags::stock()))
    })
}

/// The level item named here, including when a script label refers to it.
pub fn map_name_at(src: &str, pos: Position, names: &Index) -> Option<Name> {
    with(src, |m| map_names::at(m, m.li.offset(pos), names))
}

/// What the token at `pos` is: a name's declaration and its type there,
/// an API entry's signature, capability and status, an event, a label and
/// what a map needs for it, a keyword.
pub fn hover(src: &str, pos: Position) -> Option<Hover> {
    with(src, |m| info::hover(m, m.li.offset(pos)))
}

/// The signature of the call (or `on` handler) around `pos`.
pub fn signature_help(src: &str, pos: Position) -> Option<SignatureHelp> {
    with(src, |m| info::signature_help(m, m.li.offset(pos)))
}

/// Where the name at `pos` is declared (a label's `label` line).
pub fn definition(src: &str, pos: Position) -> Vec<Location> {
    with(src, |m| info::definition(m, m.li.offset(pos)))
}

/// Every use of the name at `pos`, its declaration first.
pub fn references(src: &str, pos: Position) -> Vec<Location> {
    with(src, |m| info::references(m, m.li.offset(pos)))
}

/// Every use of the name at `pos`, in source order, each marked as a
/// write (the declaration, an assignment) or a read.
pub fn highlights(src: &str, pos: Position) -> Vec<Highlight> {
    with(src, |m| info::highlights(m, m.li.offset(pos)))
}

/// The name a rename at `pos` would rename, or why there is none: no
/// name there, or a palette (named by its string).
pub fn prepare_rename(src: &str, pos: Position) -> Result<PrepareRename, String> {
    with(src, |m| fix::prepare_rename(m, m.li.offset(pos)))
}

/// The parameter names at a call's arguments and the labels of a
/// `settings { }` or `preset` line's values, over the lines of `range`
/// (LSP's `textDocument/inlayHint`).
pub fn inlay_hints(src: &str, range: Range) -> Vec<InlayHint> {
    with(src, |m| hints::inlay_hints(m, range))
}

/// The lenses on the `rules` header (Check, Run in game) and on each
/// handler (its worst-case ops against the tick budget), when the script
/// builds (LSP's `textDocument/codeLens`).
pub fn code_lenses(src: &str) -> Vec<CodeLens> {
    with(src, hints::code_lenses)
}

/// The foldable spans: each bracketed block, table or list over more
/// than one line, each run of two or more comment lines, and each
/// `// region` ... `// endregion` pair. Sorted by start line, one per
/// start line (the longest).
pub fn folding_ranges(src: &str) -> Vec<FoldingRange> {
    with(src, fold::folding_ranges)
}

/// Every comment, literal, keyword, name and operator, classified, in
/// source order.
pub fn semantic_tokens(src: &str) -> Vec<Token> {
    with(src, info::semantic_tokens)
}

/// The document outline: the header, then each declaration, preset and
/// handler in source order.
pub fn symbols(src: &str) -> Vec<Symbol> {
    with(src, info::symbols)
}
