//! The `layout!` invocations of `guest-layout`, read as text: every view with
//! each field's constant, name, offset and size. `FieldInfo` lacks the
//! constant's name, so the tool reads the source.

use std::collections::BTreeMap;
use std::path::Path;

use proc_macro2::{Delimiter, TokenTree};
use syn::visit::Visit;

use super::rewrite::FieldDef;

/// Every view declared by a `layout!` in `src`.
pub fn parse_views(src: &str) -> Result<BTreeMap<String, Vec<FieldDef>>, String> {
    let ast = syn::parse_file(src).map_err(|e| e.to_string())?;
    let mut v = Views::default();
    v.visit_file(&ast);
    Ok(v.views)
}

/// Every view under `dir`, from each `.rs` file.
pub fn load_views(dir: &Path) -> Result<BTreeMap<String, Vec<FieldDef>>, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let rd = std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e == "rs") {
                let s = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                if s.contains("layout!") {
                    out.extend(parse_views(&s).map_err(|e| format!("{}: {e}", p.display()))?);
                }
            }
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Views {
    views: BTreeMap<String, Vec<FieldDef>>,
}

impl<'ast> Visit<'ast> for Views {
    fn visit_item_macro(&mut self, n: &'ast syn::ItemMacro) {
        if n.mac.path.segments.last().is_some_and(|s| s.ident == "layout") {
            if let Some((name, fields)) = parse_layout(n.mac.tokens.clone()) {
                self.views.insert(name, fields);
            }
        }
        syn::visit::visit_item_macro(self, n);
    }
}

/// `struct Name : SIZE { KONST field @ OFFSET : type, ... }`, attributes and
/// visibility skipped.
fn parse_layout(tokens: proc_macro2::TokenStream) -> Option<(String, Vec<FieldDef>)> {
    let ts: Vec<TokenTree> = tokens.into_iter().collect();
    let i = ts.iter().position(|t| matches!(t, TokenTree::Ident(i) if i == "struct"))?;
    let TokenTree::Ident(name) = ts.get(i + 1)? else { return None };
    let body = ts.iter().skip(i + 2).find_map(|t| match t {
        TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => Some(g.stream()),
        _ => None,
    })?;
    Some((name.to_string(), parse_fields(body.into_iter().collect())))
}

fn parse_fields(ts: Vec<TokenTree>) -> Vec<FieldDef> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < ts.len() {
        // `#[doc]` attributes.
        if matches!(&ts[i], TokenTree::Punct(p) if p.as_char() == '#') {
            i += 2;
            continue;
        }
        let (Some(TokenTree::Ident(konst)), Some(TokenTree::Ident(field)), Some(TokenTree::Punct(at)), Some(TokenTree::Literal(off))) =
            (ts.get(i), ts.get(i + 1), ts.get(i + 2), ts.get(i + 3))
        else {
            i += 1;
            continue;
        };
        if at.as_char() != '@' {
            i += 1;
            continue;
        }
        // `:` then the type up to the next comma outside angle brackets.
        let mut j = i + 5;
        let mut depth = 0i32;
        let mut ty = String::new();
        while j < ts.len() {
            match &ts[j] {
                TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
                TokenTree::Punct(p) if p.as_char() == '>' => depth -= 1,
                TokenTree::Punct(p) if p.as_char() == ',' && depth <= 0 => break,
                _ => {}
            }
            ty.push_str(&ts[j].to_string());
            j += 1;
        }
        if let Some(offset) = parse_int(&off.to_string()) {
            out.push(FieldDef { konst: konst.to_string(), name: field.to_string(), offset, size: prim_size(ty.trim()) });
        }
        i = j + 1;
    }
    out
}

fn parse_int(s: &str) -> Option<u32> {
    let s: String = s.chars().filter(|c| *c != '_').collect();
    let s = s.trim_end_matches("u32");
    match s.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// Bytes of a primitive field type; 0 for any other type, which the rules
/// then never match.
fn prim_size(ty: &str) -> u32 {
    match ty {
        "u8" | "i8" | "bool" => 1,
        "u16" | "i16" => 2,
        "u32" | "i32" | "f32" => 4,
        "u64" | "i64" | "f64" => 8,
        _ => 0,
    }
}
