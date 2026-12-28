use crate::{Catalog, Datum, Expression, Literal, Result, Scenario, invalid};
use std::collections::BTreeSet;
use std::fmt::Write;

pub const MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;

/// One definition of a scenario: a global or a script, by its index in
/// its table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Item {
    Global(usize),
    Script(usize),
}

/// Where one node is in rendered source: an atom, or the function-name
/// position of a call (`head`, with the call node's datum). Byte offsets
/// into the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub datum: Datum,
    pub head: bool,
}

/// A place in a script's source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// The atom among those of the script's body in [`ItemSource::tokens`]
    /// order, from 0. The header's atoms are not counted.
    pub token: usize,
    /// The atom's line, from 1, in the text [`Scenario::decompile_each`]
    /// writes for the script.
    pub line: u32,
}

/// One definition's source and the place of each node in it.
#[derive(Debug, Clone)]
pub struct ItemSource {
    pub item: Item,
    pub name: String,
    pub source: String,
    pub tokens: Vec<Token>,
}

#[derive(Debug, Clone)]
pub struct Decompiled {
    pub source: String,
    /// Wire-node occurrences represented (call + name = two).
    pub emitted_nodes: usize,
    /// Unique wire slots represented; sharing can make this smaller.
    pub unique_nodes: usize,
}

impl Scenario {
    pub fn decompile(&self, catalog: &Catalog, script: Option<&str>) -> Result<Decompiled> {
        self.decompile_with_budget(catalog, script, MAX_SOURCE_BYTES)
    }

    /// Set a smaller output byte budget. Every append, including headers,
    /// escaping and closing delimiters, is checked before allocating it.
    /// This limits output bytes, not all working memory used by validation.
    pub fn decompile_with_budget(
        &self,
        catalog: &Catalog,
        script: Option<&str>,
        bytes: usize,
    ) -> Result<Decompiled> {
        self.validate(catalog)?;
        let selected = if let Some(name) = script {
            vec![self.script(name)?]
        } else {
            self.scripts.iter().collect()
        };
        let mut out = self.renderer(bytes);
        if script.is_none() {
            for g in &self.globals {
                out.source.push(&global_header(catalog, g)?)?;
                out.expression(g.root)?;
                out.source.push(")\n\n")?;
            }
        }
        for s in selected {
            out.source.push(&script_header(catalog, s)?)?;
            out.expression(s.root)?;
            out.source.push(")\n\n")?;
        }
        Ok(Decompiled {
            source: out.source.text,
            emitted_nodes: out.emitted,
            unique_nodes: out.seen.len(),
        })
    }

    /// Every global, then every script, each as its own source with the
    /// place of every atom and call name in it. One validation for all.
    pub fn decompile_each(&self, catalog: &Catalog) -> Result<Vec<ItemSource>> {
        self.validate(catalog)?;
        let items = (0..self.globals.len())
            .map(Item::Global)
            .chain((0..self.scripts.len()).map(Item::Script));
        items
            .map(|item| {
                let mut out = self.renderer(MAX_SOURCE_BYTES);
                let (header, root, name) = match item {
                    Item::Global(i) => {
                        let g = &self.globals[i];
                        (global_header(catalog, g)?, g.root, g.name()?)
                    }
                    Item::Script(i) => {
                        let s = &self.scripts[i];
                        (script_header(catalog, s)?, s.root, s.name()?)
                    }
                };
                out.source.push(&header)?;
                out.expression(root)?;
                out.source.push(")\n")?;
                Ok(ItemSource {
                    item,
                    name: name.to_owned(),
                    source: out.source.text,
                    tokens: out.tokens,
                })
            })
            .collect()
    }

    /// Where the call (or atom) `datum` is in script `script`'s source.
    /// Writes that script's body only, and validates nothing else.
    pub fn place(&self, script: usize, datum: Datum) -> Option<Place> {
        let body = self.body(script)?;
        let token = body.1.iter().position(|t| t.datum == datum)?;
        Some(Place { token, line: line_of(&body.0, body.1[token].start) })
    }

    /// The call whose function name is atom `token` of script `script`
    /// ([`Place::token`]), and its place. `None` for an atom that is not a
    /// call's name, and past the end.
    pub fn call_at(&self, script: usize, token: usize) -> Option<(Datum, Place)> {
        let body = self.body(script)?;
        let found = body.1.get(token).filter(|t| t.head)?;
        Some((found.datum, Place { token, line: line_of(&body.0, found.start) }))
    }

    /// Script `script`'s body as the renderer writes it, without its
    /// header line.
    fn body(&self, script: usize) -> Option<(String, Vec<Token>)> {
        let mut out = self.renderer(MAX_SOURCE_BYTES);
        out.expression(self.scripts.get(script)?.root).ok()?;
        Some((out.source.text, out.tokens))
    }

    fn renderer(&self, bytes: usize) -> Renderer<'_> {
        Renderer {
            scenario: self,
            source: Output::new(bytes.min(MAX_SOURCE_BYTES)),
            emitted: 0,
            seen: BTreeSet::new(),
            budget: self.nodes.len().saturating_mul(16).max(1024),
            tokens: Vec::new(),
        }
    }
}

/// The line, in a definition's source, of byte `at` of its body.
fn line_of(body: &str, at: usize) -> u32 {
    // Line 1 is the header; a name or string holds no raw newline.
    2 + body[..at].bytes().filter(|&b| b == b'\n').count() as u32
}

/// The byte range of atom `token` ([`Place::token`]) in `definition`, the
/// source of one script or global however it is laid out: comments are
/// skipped and a string is one atom. A script whose body is several
/// expressions has a `begin` the source does not write; it is token 0, and
/// answers with the definition's name.
pub fn atom_span(definition: &str, token: usize) -> Option<std::ops::Range<usize>> {
    atom_spans(definition).into_iter().nth(token)
}

/// The byte range of every atom of `definition`'s body, in the order
/// [`Place::token`] counts them. Empty when it is no definition.
pub fn atom_spans(definition: &str) -> Vec<std::ops::Range<usize>> {
    body_atoms(definition).unwrap_or_default()
}

fn body_atoms(definition: &str) -> Option<Vec<std::ops::Range<usize>>> {
    use crate::ide::syntax::{self, Node};
    let tree = syntax::parse(definition);
    let list = tree.items.iter().find_map(Node::list)?;
    let word = |i: usize| list.items.get(i).and_then(|n| n.atom(definition));
    let script = word(0) == Some("script");
    let header = if script && matches!(word(1), Some("static" | "stub")) { 4 } else { 3 };
    let body = list.items.get(header..)?;
    let mut out = Vec::new();
    if script && body.len() > 1 {
        let (start, end) = list.items[header - 1].span();
        out.push(start..end);
    }
    let mut left: Vec<&Node> = body.iter().rev().collect();
    while let Some(node) = left.pop() {
        match node {
            Node::List(inner) => left.extend(inner.items.iter().rev()),
            _ => {
                let (start, end) = node.span();
                out.push(start..end);
            }
        }
    }
    Some(out)
}

fn global_header(catalog: &Catalog, g: &crate::Global) -> Result<String> {
    Ok(format!(
        "(global {} {}\n",
        symbol(catalog.type_name(g.value_type)?),
        symbol(g.name()?)
    ))
}

/// Whether a script of this kind (its index in `Catalog::script_kinds`)
/// names its return type in its header: `(script <kind> <type> <name>`.
pub fn script_kind_has_type(kind: u16) -> bool {
    matches!(kind, 3 | 4)
}

fn script_header(catalog: &Catalog, s: &crate::Script) -> Result<String> {
    let kind = catalog
        .script_kinds
        .get(s.kind as usize)
        .ok_or_else(|| invalid("invalid script kind"))?;
    let mut header = format!("(script {}", symbol(kind));
    if script_kind_has_type(s.kind) {
        header.push_str(&format!(" {}", symbol(catalog.type_name(s.return_type)?)));
    }
    header.push_str(&format!(" {}\n", symbol(s.name()?)));
    Ok(header)
}
struct Output {
    text: String,
    limit: usize,
}
impl Output {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
        }
    }
    fn push(&mut self, value: &str) -> Result<()> {
        if value.len() > self.limit.saturating_sub(self.text.len()) {
            return Err(invalid("source byte budget exceeded"));
        }
        self.text.push_str(value);
        Ok(())
    }
}
struct Renderer<'a> {
    scenario: &'a Scenario,
    source: Output,
    emitted: usize,
    seen: BTreeSet<Datum>,
    budget: usize,
    tokens: Vec<Token>,
}
enum Event {
    Expression(Datum, usize),
    Arguments(Datum, usize),
    Close,
}
impl Renderer<'_> {
    fn mark(&mut self, start: usize, datum: Datum, head: bool) {
        self.tokens.push(Token {
            start,
            end: self.source.text.len(),
            datum,
            head,
        });
    }
    fn count(&mut self, datum: Datum) -> Result<()> {
        self.emitted += 1;
        if self.emitted > self.budget {
            return Err(invalid("source node expansion budget exceeded"));
        }
        self.seen.insert(datum);
        Ok(())
    }
    fn expression(&mut self, root: Datum) -> Result<()> {
        self.source.push("  ")?;
        let mut stack = vec![Event::Expression(root, 1)];
        while let Some(event) = stack.pop() {
            match event {
                Event::Close => self.source.push(")")?,
                Event::Arguments(datum, depth) => {
                    if datum == Datum::NULL {
                        continue;
                    }
                    let n = *self.scenario.node(datum)?;
                    if n.atom() {
                        self.source.push(" ")?;
                    } else {
                        self.source.push("\n")?;
                        for _ in 0..depth.min(32) {
                            self.source.push("  ")?;
                        }
                    }
                    stack.push(Event::Arguments(n.next, depth));
                    stack.push(Event::Expression(datum, depth));
                }
                Event::Expression(datum, depth) => {
                    self.count(datum)?;
                    let n = *self.scenario.node(datum)?;
                    if n.atom() {
                        let start = self.source.text.len();
                        self.source.push(&self.atom(datum)?)?;
                        self.mark(start, datum, false);
                    } else {
                        let head_datum = Datum(n.data);
                        let head = *self.scenario.node(head_datum)?;
                        self.count(head_datum)?;
                        self.source.push("(")?;
                        let start = self.source.text.len();
                        self.source
                            .push(&symbol(self.scenario.string(head.string_offset)?))?;
                        self.mark(start, datum, true);
                        stack.push(Event::Close);
                        stack.push(Event::Arguments(head.next, depth + 1));
                    }
                }
            }
        }
        Ok(())
    }
    fn atom(&self, datum: Datum) -> Result<String> {
        let literal = match self.scenario.expression(datum)? {
            Expression::Global { name, .. } => return Ok(symbol(name)),
            Expression::Atom { literal, .. } => literal,
            _ => return Err(invalid("expected atom")),
        };
        Ok(match literal {
            Literal::Void => "none".into(),
            Literal::Boolean(value) => value.to_string(),
            Literal::RealBits(bits) => {
                let value = f32::from_bits(bits);
                if value.is_finite() {
                    format!("{value:?}")
                } else {
                    format!("#real-bits:{bits:08x}")
                }
            }
            Literal::Short(value) => value.to_string(),
            Literal::Long(value) => value.to_string(),
            Literal::String(bytes) => quoted_bytes(bytes),
            Literal::Symbol { spelling, .. } | Literal::FunctionName(spelling) => symbol(spelling),
        })
    }
}
fn symbol(s: &str) -> String {
    if s.is_empty()
        || s.chars()
            .any(|c| c.is_whitespace() || c.is_control() || "()\";\\".contains(c))
    {
        quoted(s)
    } else {
        s.to_owned()
    }
}
fn quoted_bytes(bytes: &[u8]) -> String {
    let mut out = String::from("\"");
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            32..=126 => out.push(b as char),
            _ => write!(out, "\\x{b:02x}").unwrap(),
        }
    }
    out.push('"');
    out
}
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => write!(out, "\\u{{{:x}}}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Independently tokenize and count the rendered Lisp-like definitions.
/// This is a node-count check, not compilation back to identical
/// datums, inferred types, resource IDs or salt/allocation history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceCounts {
    pub scripts: usize,
    pub globals: usize,
    pub nodes: usize,
}
pub fn source_counts(source: &str) -> Result<SourceCounts> {
    #[derive(PartialEq)]
    enum Token<'a> {
        Open,
        Close,
        Atom(&'a str),
    }
    let mut tokens = Vec::new();
    let b = source.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            c if c.is_ascii_whitespace() => i += 1,
            b';' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            b')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                loop {
                    if i >= b.len() {
                        return Err(invalid("unterminated source string"));
                    }
                    match b[i] {
                        b'\\' => {
                            i += 2;
                        }
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                tokens.push(Token::Atom(&source[start..i]));
            }
            _ => {
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !b"();\"".contains(&b[i]) {
                    i += 1;
                }
                tokens.push(Token::Atom(&source[start..i]));
            }
        }
    }
    let mut result = SourceCounts::default();
    let mut at = 0;
    while at < tokens.len() {
        if tokens.get(at) != Some(&Token::Open) {
            return Err(invalid("expected source definition"));
        }
        at += 1;
        let header = match tokens.get(at) {
            Some(Token::Atom("global")) => {
                result.globals += 1;
                3
            }
            Some(Token::Atom("script")) => {
                result.scripts += 1;
                if matches!(tokens.get(at + 1), Some(Token::Atom("static" | "stub"))) {
                    4
                } else {
                    3
                }
            }
            _ => return Err(invalid("expected script/global definition")),
        };
        if !(at..at + header).all(|i| matches!(tokens.get(i), Some(Token::Atom(_)))) {
            return Err(invalid("malformed definition header"));
        }
        at += header;
        // Nonrecursive expression parser. Each call list requires a head atom;
        // its opening list and head atom together represent two wire nodes.
        let mut depth = 0usize;
        loop {
            match tokens.get(at) {
                Some(Token::Open) => {
                    result.nodes += 2;
                    if !matches!(tokens.get(at + 1), Some(Token::Atom(_))) {
                        return Err(invalid("call has no function atom"));
                    }
                    depth += 1;
                    at += 2;
                }
                Some(Token::Atom(_)) => {
                    result.nodes += 1;
                    at += 1;
                    if depth == 0 {
                        break;
                    }
                }
                Some(Token::Close) if depth != 0 => {
                    depth -= 1;
                    at += 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => return Err(invalid("malformed source expression")),
            }
        }
        if tokens.get(at) != Some(&Token::Close) {
            return Err(invalid("definition must have one root expression"));
        }
        at += 1;
    }
    Ok(result)
}

#[cfg(test)]
mod budget_tests {
    #[test]
    fn failed_append_never_overshoots_or_changes_output() {
        let mut out = super::Output::new(4);
        out.push("abc").unwrap();
        assert!(out.push("expanded atom").is_err());
        assert_eq!(out.text, "abc");
        out.push(")").unwrap();
        assert_eq!(out.text.len(), 4);
        assert!(out.push("\n").is_err());
    }
}

#[cfg(test)]
mod each_tests {
    use crate::fixture::{Builtin, Exe, Tables};
    use crate::{Expression, Item};

    #[test]
    fn each_definition_renders_alone_with_the_place_of_every_node() {
        // Invented names at the value types the reader dispatches on.
        let mut types: Vec<String> = (0..10).map(|i| format!("t{i}")).collect();
        for (i, n) in [
            (2, "function_name"),
            (4, "void"),
            (7, "short"),
            (9, "string"),
        ] {
            types[i] = n.to_owned();
        }
        let catalog = Exe {
            types,
            builtins: vec![
                Builtin::default(),
                Builtin {
                    returns: 4,
                    parameters: vec![9, 7],
                    ..Builtin::default()
                },
            ],
            ..Exe::default()
        }
        .catalog();
        let mut t = Tables::new();
        let g = t.value(7, 4);
        t.global_definition("count", 7, g);
        let text = t.literal(9, "hi", 0);
        let count = t.global(0, "count", 7);
        let root = t.call(1, "invented_print", 4, &[text, count]);
        t.script("main", 0, 4, root);
        let s = t.scenario();
        let each = s.decompile_each(&catalog).unwrap();
        assert_eq!(
            each.iter()
                .map(|e| (e.item, e.name.as_str()))
                .collect::<Vec<_>>(),
            [(Item::Global(0), "count"), (Item::Script(0), "main")]
        );
        assert_eq!(each[0].source, "(global short count\n  4)\n");
        let main = &each[1];
        assert_eq!(
            main.source,
            "(script startup main\n  (invented_print \"hi\" count))\n"
        );
        let spans: Vec<_> = main
            .tokens
            .iter()
            .map(|t| (&main.source[t.start..t.end], t.head))
            .collect();
        assert_eq!(
            spans,
            [
                ("invented_print", true),
                ("\"hi\"", false),
                ("count", false)
            ]
        );
        assert!(matches!(
            s.expression(main.tokens[2].datum).unwrap(),
            Expression::Global { name: "count", .. }
        ));
    }
}

#[cfg(test)]
mod place_tests {
    use crate::fixture::{Builtin, Exe, Tables};
    use crate::{Place, atom_span};

    #[test]
    fn a_place_is_the_same_atom_in_rendered_and_relaid_source() {
        let mut types: Vec<String> = (0..10).map(|i| format!("t{i}")).collect();
        for (i, n) in [(2, "function_name"), (4, "void"), (7, "short"), (9, "string")] {
            types[i] = n.to_owned();
        }
        let catalog = Exe {
            types,
            builtins: vec![
                // `begin`: its arguments have no parameter list.
                Builtin { returns: 4, flags: 2, ..Builtin::default() },
                Builtin { returns: 4, parameters: vec![9, 7], ..Builtin::default() },
                Builtin { returns: 4, parameters: vec![9, 7], ..Builtin::default() },
            ],
            ..Exe::default()
        }
        .catalog();
        let mut t = Tables::new();
        let text = t.literal(9, "a (b) ;c", 0);
        let one = t.value(7, 1);
        let first = t.call(1, "say", 4, &[text, one]);
        let two = t.value(7, 2);
        let text = t.literal(9, "x", 0);
        let second = t.call(2, "shout", 4, &[text, two]);
        let root = t.call(0, "begin", 4, &[first, second]);
        t.script("main", 0, 4, root);
        let s = t.scenario();
        let rendered = &s.decompile_each(&catalog).unwrap()[0];
        let relaid = "; (nothing) \"here\"\n(script startup main ;* (say) *;\n\n  (say \"a (b) ;c\" ; (shout)\n 1) (shout\n\"x\" 2))\n";
        // Three expressions of text for the rendered one: `begin` is implied.
        for (token, want) in ["main", "say", "\"a (b) ;c\"", "1", "shout", "\"x\"", "2"].iter().enumerate() {
            let span = atom_span(relaid, token).unwrap();
            assert_eq!(&relaid[span], *want);
            let span = atom_span(&rendered.source, token).unwrap();
            let here = &rendered.tokens[token];
            assert_eq!(span, here.start..here.end, "token {token}");
            let place = s.place(0, here.datum).unwrap();
            assert_eq!(place.token, token);
            assert_eq!(place.line as usize, 1 + rendered.source[..here.start].matches('\n').count());
        }
        assert_eq!(atom_span(relaid, 7), None);
        assert_eq!(s.call_at(0, 4), Some((second, Place { token: 4, line: rendered.source[..rendered.tokens[4].start].matches('\n').count() as u32 + 1 })));
        assert_eq!(s.call_at(0, 3), None, "a literal is not a call");
        assert_eq!(s.call_at(1, 0), None);
        assert_eq!(atom_span("(global short count (+ 1 2))", 0), Some(21..22));
        assert_eq!(atom_span("(script static void f (a))", 0), Some(23..24));
    }
}
