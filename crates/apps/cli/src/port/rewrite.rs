//! The rewrite rules of `h2 port plumb` (docs/apps/cli/translated-tier.md,
//! "The rewrite tool"): one file's text in, the same text with its plumbing
//! in the one form each kind has, and a row for every site rewritten or left.
//!
//! Rewrites are text spans: only the matched expression changes and the rest
//! of the file keeps its bytes. A pass collects edits, applies the ones that
//! do not overlap (outermost first) and parses again, until a pass finds
//! nothing, so the result is a fixed point and a second run changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use guest_layout::points::Loc;
use proc_macro2::{LineColumn, TokenTree};
use quote::ToTokens;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{BinOp, Expr, ExprMethodCall, ItemConst, ItemFn, ImplItemFn, ItemMod, Lit, Local, Member, Pat};

/// A named guest function, as far as the rules need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointInfo {
    pub name: String,
    pub addr: u32,
    /// The `Sig`'s arguments in order; `None` when the point has no read
    /// signature (opaque or a site).
    pub args: Option<Vec<(String, Loc)>>,
}

/// One declared field of a `layout!` view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDef {
    pub konst: String,
    pub name: String,
    pub offset: u32,
    /// Bytes; 0 when the type is not a primitive the tool knows.
    pub size: u32,
}

/// `ports/names.toml`: names for functions without a point and view types
/// for arguments and locals.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub functions: BTreeMap<u32, String>,
    /// `fn.var` (or `*.var` for any function) to a view name.
    pub views: BTreeMap<String, String>,
}

/// What the rules look up.
pub struct Ctx<'a> {
    pub point_at: &'a dyn Fn(u32) -> Option<PointInfo>,
    pub point_named: &'a dyn Fn(&str) -> Option<PointInfo>,
    /// Callees that are members of this cluster or of a `tier = "rust"`
    /// cluster, each with the path of its port function (`None`: no point,
    /// so no name).
    pub ported: &'a BTreeMap<u32, Option<String>>,
    pub views: &'a BTreeMap<String, Vec<FieldDef>>,
    pub names: &'a Names,
}

/// One report row: a site rewritten (`note` is `before -> after`) or left
/// (`note` is the reason).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub rule: u8,
    pub file: String,
    pub line: usize,
    pub rewritten: bool,
    pub note: String,
}

struct Edit {
    start: usize,
    end: usize,
    text: String,
    row: Row,
}

struct Pass {
    edits: Vec<Edit>,
    left: Vec<Row>,
    used_consts: BTreeSet<String>,
}

/// Rewrites `src`, the contents of `file`. Returns the new text and the
/// report rows (rewritten sites first, then the sites left). `Err` when the
/// file does not parse.
pub fn plumb(file: &str, src: &str, cx: &Ctx) -> Result<(String, Vec<Row>), String> {
    let mut text = src.to_owned();
    let mut done = Vec::new();
    let mut left = Vec::new();
    let mut consts = BTreeSet::new();
    for _ in 0..8 {
        let p = pass(file, &text, cx)?;
        left = p.left;
        consts.extend(p.used_consts);
        if p.edits.is_empty() {
            break;
        }
        let (t, rows) = apply(&text, p.edits);
        text = t;
        done.extend(rows);
    }
    let (t, rows) = drop_dead_consts(file, &text, &consts)?;
    done.extend(rows);
    done.extend(left);
    Ok((t, done))
}

/// Applies the edits that do not overlap, outermost first.
fn apply(src: &str, mut edits: Vec<Edit>) -> (String, Vec<Row>) {
    edits.sort_by(|a, b| a.start.cmp(&b.start).then((b.end - b.start).cmp(&(a.end - a.start))));
    let mut out = String::with_capacity(src.len());
    let mut rows = Vec::new();
    let mut cursor = 0usize;
    for e in edits {
        if e.start < cursor {
            continue;
        }
        out.push_str(&src[cursor..e.start]);
        out.push_str(&e.text);
        cursor = e.end;
        rows.push(e.row);
    }
    out.push_str(&src[cursor..]);
    (out, rows)
}

fn pass(file: &str, src: &str, cx: &Ctx) -> Result<Pass, String> {
    let ast = syn::parse_file(src).map_err(|e| format!("{file}: {e}"))?;
    let mut starts = vec![0usize];
    for (i, b) in src.bytes().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    let mut scan = Scan::default();
    scan.visit_file(&ast);
    let mut v = V {
        file,
        src,
        starts,
        cx,
        consts: scan.consts,
        addr_mod: None,
        fn_names: Vec::new(),
        locals: Vec::new(),
        edits: Vec::new(),
        left: Vec::new(),
        used_consts: BTreeSet::new(),
        inserted: BTreeSet::new(),
    };
    if let Some(m) = &scan.addr_mod {
        v.addr_mod = v.addr_mod_at(m);
    }
    v.visit_file(&ast);
    Ok(Pass { edits: v.edits, left: v.left, used_consts: v.used_consts })
}

#[derive(Default)]
struct Scan {
    consts: BTreeMap<String, u32>,
    addr_mod: Option<ItemMod>,
}

impl<'ast> Visit<'ast> for Scan {
    fn visit_item_const(&mut self, n: &'ast ItemConst) {
        if let Some(v) = int_value(&n.expr) {
            self.consts.insert(n.ident.to_string(), v);
        }
        syn::visit::visit_item_const(self, n);
    }
    fn visit_item_mod(&mut self, n: &'ast ItemMod) {
        if n.ident == "addr" && n.content.is_some() && self.addr_mod.is_none() {
            self.addr_mod = Some(n.clone());
        }
        syn::visit::visit_item_mod(self, n);
    }
}

struct AddrMod {
    insert_at: usize,
    indent: String,
    own_line: bool,
}

struct V<'a> {
    file: &'a str,
    src: &'a str,
    starts: Vec<usize>,
    cx: &'a Ctx<'a>,
    consts: BTreeMap<String, u32>,
    addr_mod: Option<AddrMod>,
    fn_names: Vec<String>,
    locals: Vec<BTreeMap<String, String>>,
    edits: Vec<Edit>,
    left: Vec<Row>,
    used_consts: BTreeSet<String>,
    inserted: BTreeSet<String>,
}

const REGS: &[&str] = &["eax", "al", "ax", "ecx", "edx", "ebx", "esi", "edi", "xmm0", "xmm5"];

fn int_value(e: &Expr) -> Option<u32> {
    match e {
        Expr::Lit(l) => match &l.lit {
            Lit::Int(i) => i.base10_parse::<u32>().ok(),
            _ => None,
        },
        Expr::Paren(p) => int_value(&p.expr),
        _ => None,
    }
}

fn reg_name(l: Loc) -> Option<&'static str> {
    match l {
        Loc::Eax => Some("eax"),
        Loc::Al => Some("al"),
        Loc::Ecx => Some("ecx"),
        Loc::Edx => Some("edx"),
        Loc::Ebx => Some("ebx"),
        Loc::Esi => Some("esi"),
        Loc::Edi => Some("edi"),
        Loc::Xmm0 => Some("xmm0"),
        Loc::Ax => Some("ax"),
        Loc::Xmm5 => Some("xmm5"),
        Loc::Stack(_) => None,
    }
}

/// A draft guest call: `GuestCall::new(target).ecx(a).args(vec![b, c])`.
struct Chain {
    target: Expr,
    regs: Vec<(String, Expr)>,
    args: Vec<Expr>,
}

fn parse_chain(e: &Expr) -> Option<Chain> {
    match e {
        Expr::Call(c) => {
            let Expr::Path(p) = &*c.func else { return None };
            let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
            let n = segs.len();
            if n >= 2 && segs[n - 2] == "GuestCall" && segs[n - 1] == "new" && c.args.len() == 1 {
                return Some(Chain { target: c.args[0].clone(), regs: Vec::new(), args: Vec::new() });
            }
            None
        }
        Expr::MethodCall(m) => {
            let mut ch = parse_chain(&m.receiver)?;
            let name = m.method.to_string();
            if name == "args" && m.args.len() == 1 {
                ch.args = match &m.args[0] {
                    Expr::Macro(mac) if mac.mac.path.is_ident("vec") => {
                        let p = Punctuated::<Expr, syn::Token![,]>::parse_terminated.parse2(mac.mac.tokens.clone()).ok()?;
                        p.into_iter().collect()
                    }
                    Expr::Array(a) => a.elems.iter().cloned().collect(),
                    _ => return None,
                };
            } else if REGS.contains(&name.as_str()) && m.args.len() == 1 {
                ch.regs.push((name, m.args[0].clone()));
            } else {
                return None;
            }
            Some(ch)
        }
        Expr::Paren(p) => parse_chain(&p.expr),
        _ => None,
    }
}

fn pat_ident(p: &Pat) -> Option<String> {
    match p {
        Pat::Ident(i) => Some(i.ident.to_string()),
        Pat::Type(t) => pat_ident(&t.pat),
        _ => None,
    }
}

fn width(method: &str) -> Option<u32> {
    let t = method.strip_prefix("read_").or_else(|| method.strip_prefix("write_"))?;
    match t {
        "u8" | "i8" => Some(1),
        "u16" | "i16" => Some(2),
        "u32" | "i32" | "f32" => Some(4),
        "u64" | "i64" | "f64" => Some(8),
        _ => None,
    }
}

/// `base.wrapping_add(N)` or `base + N`.
fn parse_offset(e: &Expr) -> Option<(&Expr, u32)> {
    match e {
        Expr::Paren(p) => parse_offset(&p.expr),
        Expr::MethodCall(m) if m.method == "wrapping_add" && m.args.len() == 1 => Some((&*m.receiver, int_value(&m.args[0])?)),
        Expr::Binary(b) if matches!(b.op, BinOp::Add(_)) => Some((&*b.left, int_value(&b.right)?)),
        _ => None,
    }
}

/// `x` or `x.addr`: the local the access is based on.
fn base_var(e: &Expr) -> Option<String> {
    match e {
        Expr::Paren(p) => base_var(&p.expr),
        Expr::Path(p) => p.path.get_ident().map(|i| i.to_string()),
        Expr::Field(f) => match (&*f.base, &f.member) {
            (Expr::Path(p), Member::Named(n)) if n == "addr" => p.path.get_ident().map(|i| i.to_string()),
            _ => None,
        },
        _ => None,
    }
}

struct Target {
    addr: u32,
    /// The local constant the target names, if it does.
    konst: Option<String>,
}

impl<'a> V<'a> {
    fn off(&self, lc: LineColumn) -> usize {
        let Some(&ls) = self.starts.get(lc.line.saturating_sub(1)) else { return self.src.len() };
        self.src[ls..].char_indices().nth(lc.column).map(|(i, _)| ls + i).unwrap_or(self.src.len())
    }

    /// The byte span of an expression or item: first token's start to last
    /// token's end.
    fn range(&self, t: &impl ToTokens) -> Option<(usize, usize)> {
        let ts: Vec<TokenTree> = t.to_token_stream().into_iter().collect();
        let (f, l) = (ts.first()?, ts.last()?);
        Some((self.off(f.span().start()), self.off(l.span().end())))
    }

    fn text(&self, t: &impl ToTokens) -> Option<String> {
        let (s, e) = self.range(t)?;
        self.src.get(s..e).map(str::to_owned)
    }

    fn line_of(&self, byte: usize) -> usize {
        self.starts.partition_point(|&s| s <= byte)
    }

    fn left(&mut self, rule: u8, line: usize, note: String) {
        self.left.push(Row { rule, file: self.file.to_owned(), line, rewritten: false, note });
    }

    fn edit(&mut self, rule: u8, start: usize, end: usize, text: String) {
        let line = self.line_of(start);
        let before = self.src[start..end].to_owned();
        let note = if before.is_empty() { format!("added `{}`", text.trim()) } else { format!("`{before}` -> `{text}`") };
        self.edits.push(Edit { start, end, text, row: Row { rule, file: self.file.to_owned(), line, rewritten: true, note } });
    }

    fn addr_mod_at(&self, m: &ItemMod) -> Option<AddrMod> {
        let (_, end) = self.range(m)?;
        let close = end.checked_sub(1)?;
        if self.src.as_bytes().get(close) != Some(&b'}') {
            return None;
        }
        let ls = self.starts[self.line_of(close) - 1];
        let before = &self.src[ls..close];
        if before.trim().is_empty() {
            Some(AddrMod { insert_at: ls, indent: format!("{before}    "), own_line: true })
        } else {
            Some(AddrMod { insert_at: close, indent: String::new(), own_line: false })
        }
    }

    fn view_of(&self, var: &str) -> Option<String> {
        if let Some(v) = self.locals.last().and_then(|l| l.get(var)) {
            return Some(v.clone());
        }
        let n = &self.cx.names.views;
        if let Some(f) = self.fn_names.last() {
            if let Some(v) = n.get(&format!("{f}.{var}")) {
                return Some(v.clone());
            }
        }
        n.get(&format!("*.{var}")).cloned()
    }

    fn resolve_target(&self, e: &Expr) -> Option<Target> {
        match e {
            Expr::Paren(p) => self.resolve_target(&p.expr),
            Expr::Lit(_) => Some(Target { addr: int_value(e)?, konst: None }),
            Expr::Path(p) => {
                let id = p.path.segments.last()?.ident.to_string();
                let addr = *self.consts.get(&id)?;
                Some(Target { addr, konst: Some(id) })
            }
            // `points::NAME.base`, already in the rewritten form.
            Expr::Field(f) if matches!(&f.member, Member::Named(n) if n == "base") => {
                let Expr::Path(p) = &*f.base else { return None };
                let id = p.path.segments.last()?.ident.to_string();
                Some(Target { addr: (self.cx.point_named)(&id)?.addr, konst: None })
            }
            _ => None,
        }
    }

    /// Argument texts in the order of the port signature, or why the call
    /// does not fit `sig`.
    fn args_for(&self, chain: &Chain, sig: &[(String, Loc)]) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        let mut stack = 0usize;
        for (_, loc) in sig {
            let e = match loc {
                Loc::Stack(n) => {
                    stack += 1;
                    chain.args.get(usize::from(*n)).ok_or_else(|| format!("Sig has stack arg {n}, call passes {}", chain.args.len()))?
                }
                other => {
                    let r = reg_name(*other).unwrap_or("?");
                    &chain.regs.iter().rev().find(|(n, _)| n == r).ok_or_else(|| format!("Sig has {r}, call sets none"))?.1
                }
            };
            out.push(self.text(e).ok_or_else(|| "argument has no source span".to_owned())?);
        }
        if chain.args.len() != stack {
            return Err(format!("call passes {} stack args, Sig has {stack}", chain.args.len()));
        }
        for (r, _) in &chain.regs {
            if !sig.iter().any(|(_, l)| reg_name(*l) == Some(r.as_str())) {
                return Err(format!("call sets {r}, Sig lacks it"));
            }
        }
        Ok(out)
    }

    fn handle_call(&mut self, node: &ExprMethodCall) {
        let cx = self.cx;
        let (label, chain_e) = (&node.args[0], &node.args[1]);
        let Some(chain) = parse_chain(chain_e) else { return };
        let Some((nstart, nend)) = self.range(node) else { return };
        let line = self.line_of(nstart);
        let Some(tgt) = self.resolve_target(&chain.target) else {
            self.left(2, line, "call target is not a literal, a local constant or a point".into());
            return;
        };
        let addr = tgt.addr;
        let point = (cx.point_at)(addr);

        // Rule 1: the callee is ported.
        if let Some(path) = cx.ported.get(&addr) {
            let why = match (path, &point) {
                (None, _) | (_, None) => Err(format!("no point at {addr:#x}")),
                (Some(_), Some(p)) => match &p.args {
                    None => Err(format!("point {} has no read signature", p.name)),
                    Some(sig) => self.args_for(&chain, sig),
                },
            };
            match why {
                Ok(vals) => {
                    let recv = self.text(&*node.receiver).unwrap_or_else(|| "h".into());
                    let mut call = format!("{}({recv}", path.clone().unwrap_or_default());
                    for v in vals {
                        call.push_str(", ");
                        call.push_str(&v);
                    }
                    call.push(')');
                    self.edit(1, nstart, nend, call);
                    if let Some(k) = tgt.konst {
                        self.used_consts.insert(k);
                    }
                    return;
                }
                Err(w) => self.left(1, line, w),
            }
        }

        // Rule 2: the form of the call.
        let (new_target, name, from_names) = if let Some(p) = &point {
            (format!("points::{}.base", p.name), p.name.clone(), false)
        } else if let Some(n) = cx.names.functions.get(&addr) {
            (format!("addr::{n}"), n.clone(), true)
        } else {
            self.left(2, line, format!("no point at {addr:#x}, and no name in names.toml"));
            return;
        };
        if from_names && !self.ensure_const(&name, addr, line) {
            return;
        }
        if let Some((s, e)) = self.range(&chain.target) {
            if self.src[s..e] != new_target {
                self.edit(2, s, e, new_target);
                if let Some(k) = &tgt.konst {
                    self.used_consts.insert(k.clone());
                }
            }
        }
        if let Some((s, e)) = self.range(label) {
            let want = format!("\"{name}\"");
            if self.src[s..e] != want {
                self.edit(2, s, e, want);
            }
        }
        if !cx.ported.contains_key(&addr) {
            if let Some(Some(sig)) = point.as_ref().map(|p| &p.args) {
                if let Err(w) = self.args_for(&chain, sig) {
                    self.left(2, line, w);
                }
            }
        }
    }

    /// The `addr` block holds `NAME` at `addr`; adds it when it does not.
    fn ensure_const(&mut self, name: &str, addr: u32, line: usize) -> bool {
        match self.consts.get(name) {
            Some(&v) if v == addr => return true,
            Some(&v) => {
                self.left(2, line, format!("constant {name} holds {v:#x}, not {addr:#x}"));
                return false;
            }
            None => {}
        }
        if self.inserted.contains(name) {
            return true;
        }
        let Some(m) = &self.addr_mod else {
            self.left(2, line, format!("no `addr` block to hold {name}"));
            return false;
        };
        let text = if m.own_line {
            format!("{}pub const {name}: u32 = {addr:#010x};\n", m.indent)
        } else {
            format!(" pub const {name}: u32 = {addr:#010x}; ")
        };
        let at = m.insert_at;
        self.edit(2, at, at, text);
        self.inserted.insert(name.to_owned());
        true
    }

    fn handle_field(&mut self, node: &ExprMethodCall, w: u32) {
        let cx = self.cx;
        let Some((base, off)) = parse_offset(&node.args[0]) else { return };
        let Some((astart, aend)) = self.range(&node.args[0]) else { return };
        let line = self.line_of(astart);
        let Some(base_text) = self.text(base) else { return };
        let Some(var) = base_var(base) else {
            self.left(3, line, format!("raw access: `{base_text}` is not a local, at +{off:#x}"));
            return;
        };
        let Some(view) = self.view_of(&var) else {
            self.left(3, line, format!("raw access: `{var}` has no known view, at +{off:#x}"));
            return;
        };
        let Some(fields) = cx.views.get(&view) else {
            self.left(3, line, format!("no view {view} in guest-layout"));
            return;
        };
        let hits: Vec<&FieldDef> = fields.iter().filter(|f| f.offset == off && f.size == w).collect();
        match hits.as_slice() {
            [] => self.left(3, line, format!("no field at {view}+{off:#x} size {w}")),
            [f] => {
                let konst = f.konst.clone();
                self.edit(3, astart, aend, format!("{view}::{konst}.at({base_text})"));
            }
            _ => self.left(3, line, format!("{view}+{off:#x} size {w} names more than one field")),
        }
    }
}

impl<'ast, 'a> Visit<'ast> for V<'a> {
    fn visit_item_fn(&mut self, n: &'ast ItemFn) {
        self.fn_names.push(n.sig.ident.to_string());
        self.locals.push(BTreeMap::new());
        syn::visit::visit_item_fn(self, n);
        self.locals.pop();
        self.fn_names.pop();
    }

    fn visit_impl_item_fn(&mut self, n: &'ast ImplItemFn) {
        self.fn_names.push(n.sig.ident.to_string());
        self.locals.push(BTreeMap::new());
        syn::visit::visit_impl_item_fn(self, n);
        self.locals.pop();
        self.fn_names.pop();
    }

    fn visit_local(&mut self, n: &'ast Local) {
        if let (Some(var), Some(init)) = (pat_ident(&n.pat), &n.init) {
            if let Expr::Call(c) = &*init.expr {
                if let Expr::Path(p) = &*c.func {
                    let segs: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
                    let k = segs.len();
                    if k >= 2 && segs[k - 1] == "at" && self.cx.views.contains_key(&segs[k - 2]) {
                        if let Some(l) = self.locals.last_mut() {
                            l.insert(var, segs[k - 2].clone());
                        }
                    }
                }
            }
        }
        syn::visit::visit_local(self, n);
    }

    fn visit_expr_method_call(&mut self, n: &'ast ExprMethodCall) {
        let m = n.method.to_string();
        if m == "call" && n.args.len() == 2 {
            self.handle_call(n);
        } else if let Some(w) = width(&m) {
            if !n.args.is_empty() {
                self.handle_field(n, w);
            }
        }
        syn::visit::visit_expr_method_call(self, n);
    }
}

/// Deletes each of `names` that is a local constant nothing refers to any
/// more.
fn drop_dead_consts(file: &str, src: &str, names: &BTreeSet<String>) -> Result<(String, Vec<Row>), String> {
    let mut text = src.to_owned();
    let mut rows = Vec::new();
    for name in names {
        if count_word(&text, name) != 1 {
            continue;
        }
        let ast = syn::parse_file(&text).map_err(|e| format!("{file}: {e}"))?;
        let mut f = FindConst { name, found: None };
        f.visit_file(&ast);
        let Some(item) = f.found else { continue };
        let ts: Vec<TokenTree> = item.to_token_stream().into_iter().collect();
        let (Some(first), Some(last)) = (ts.first(), ts.last()) else { continue };
        let lines: Vec<usize> = std::iter::once(0).chain(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1)).collect();
        let off = |lc: LineColumn| {
            let ls = lines.get(lc.line.saturating_sub(1)).copied().unwrap_or(text.len());
            text[ls..].char_indices().nth(lc.column).map(|(i, _)| ls + i).unwrap_or(text.len())
        };
        let (mut s, mut e) = (off(first.span().start()), off(last.span().end()));
        let line_start = text[..s].rfind('\n').map_or(0, |i| i + 1);
        if text[line_start..s].trim().is_empty() {
            s = line_start;
        }
        let rest = text[e..].find('\n').map_or(text.len(), |i| e + i);
        if text[e..rest].trim().is_empty() {
            e = (rest + 1).min(text.len());
        }
        let line = lines.partition_point(|&x| x <= s);
        text.replace_range(s..e, "");
        rows.push(Row { rule: 2, file: file.to_owned(), line, rewritten: true, note: format!("removed unused constant {name}") });
    }
    Ok((text, rows))
}

struct FindConst<'n> {
    name: &'n str,
    found: Option<ItemConst>,
}

impl<'ast, 'n> Visit<'ast> for FindConst<'n> {
    fn visit_item_const(&mut self, n: &'ast ItemConst) {
        if n.ident == self.name && self.found.is_none() {
            self.found = Some(n.clone());
        }
    }
}

fn count_word(text: &str, word: &str) -> usize {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(word)
        .filter(|(i, _)| {
            let before = text[..*i].chars().next_back();
            let after = text[i + word.len()..].chars().next();
            !before.is_some_and(ident) && !after.is_some_and(ident)
        })
        .count()
}
