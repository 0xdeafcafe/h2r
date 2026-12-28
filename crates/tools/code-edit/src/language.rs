use std::ops::Range;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TokenKind {
    Keyword,
    Type,
    Function,
    Variable,
    Constant,
    String,
    Number,
    Comment,
    Operator,
    Punctuation,
    Error,
    Api,
    Parameter,
    EnumMember,
    Property,
    Namespace,
    Event,
    Enum,
    Label,
    Capability,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Completion {
    pub label: String,
    pub detail: String,
    pub documentation: String,
    /// Semantic name kind for the completion list's icons and filters.
    pub kind: Option<String>,
    /// A heading when this match belongs below the expected kind.
    pub secondary: Option<String>,
    pub edit: (Range<usize>, String),
    /// Cursor offset after applying the edit.
    pub cursor: usize,
    /// Optional placeholder selection after applying the edit.
    pub selection: Option<Range<usize>>,
}

/// The language-specific services for one code editor. Offsets and ranges use UTF-8 bytes.
pub trait Language {
    fn id(&self) -> &str;

    fn tokens(&self, _text: &str) -> Vec<Token> {
        Vec::new()
    }

    fn completions(&self, _text: &str, _byte: usize) -> Vec<Completion> {
        Vec::new()
    }

    fn completion_menu(
        &self,
        text: &str,
        byte: usize,
        _typed: Option<char>,
        _manual: bool,
        _already_open: bool,
    ) -> Vec<Completion> {
        self.completions(text, byte)
    }

    fn hover(&self, _text: &str, _byte: usize) -> Option<String> {
        None
    }

    fn signature(&self, _text: &str, _byte: usize) -> Option<String> {
        None
    }

    fn definition(&self, _text: &str, _byte: usize) -> Option<usize> {
        None
    }

    fn is_link(&self, text: &str, byte: usize) -> bool {
        self.definition(text, byte).is_some()
    }

    fn uses(&self, _text: &str, _byte: usize) -> Vec<Range<usize>> {
        Vec::new()
    }

    fn rename(&self, _text: &str, _byte: usize, _name: &str) -> Vec<(Range<usize>, String)> {
        Vec::new()
    }

    fn format(&self, _text: &str) -> Option<String> {
        None
    }

    fn folds(&self, _text: &str) -> Vec<Range<usize>> {
        Vec::new()
    }

    fn pairs(&self) -> &[(char, char)] {
        &[]
    }

    fn line_comment(&self) -> &str {
        ""
    }
}
