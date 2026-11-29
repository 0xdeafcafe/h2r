//! Read literal flags from the CLI's match arms. The help rows establish a
//! module's verbs, while shared parsers can accept options on several verbs.
use super::{Forms, literal};
use syn::{
    Arm, BinOp, Expr, ItemFn, Lit, Pat,
    visit::{self, Visit},
};

fn verb(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

fn command(form: &str) -> String {
    form.split_whitespace()
        .take_while(|s| verb(s))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn collect(source: &syn::File, local: &Forms, forms: &mut Forms) {
    let paths = local
        .iter()
        .map(|s| command(s))
        .filter(|s| !s.is_empty())
        .collect::<Forms>();
    if paths.is_empty() {
        return;
    }
    for item in &source.items {
        if let syn::Item::Fn(f) = item
            && f.sig.ident == "run"
        {
            for stmt in &f.block.stmts {
                if let syn::Stmt::Expr(Expr::Match(m), _) = stmt {
                    let routes = m
                        .arms
                        .iter()
                        .flat_map(|arm| route(&arm.pat))
                        .collect::<Forms>();
                    // Find this dispatcher's namespace from the verbs its own
                    // usage table already names. Then index every match arm,
                    // including aliases and nested service commands.
                    let prefixes = routes
                        .iter()
                        .flat_map(|r| {
                            paths
                                .iter()
                                .filter_map(move |p| p.strip_suffix(&format!(" {r}")))
                        })
                        .collect::<std::collections::BTreeSet<_>>();
                    if prefixes.len() == 1 {
                        branches(m, prefixes.first().unwrap(), forms);
                    }
                }
            }
        }
    }
    Collector {
        paths: &paths,
        function: String::new(),
        forms,
    }
    .visit_file(source);
}

fn route(p: &Pat) -> Vec<String> {
    match p {
        Pat::Lit(p) => match &p.lit {
            Lit::Str(s) if verb(&s.value()) => vec![s.value()],
            _ => vec![],
        },
        Pat::Or(p) => p.cases.iter().flat_map(route).collect(),
        Pat::Paren(p) => route(&p.pat),
        Pat::Ident(p) => p.subpat.as_ref().map(|(_, p)| route(p)).unwrap_or_default(),
        Pat::TupleStruct(p) if p.path.is_ident("Some") => p.elems.iter().flat_map(route).collect(),
        Pat::Tuple(p) => {
            let mut segments = p.elems.iter();
            let mut routes = segments.next().map(route).unwrap_or_default();
            for seg in segments {
                let next = route(seg);
                if next.is_empty() {
                    break;
                }
                routes = routes
                    .iter()
                    .flat_map(|r| next.iter().map(move |s| format!("{r} {s}")))
                    .collect();
            }
            routes
        }
        _ => vec![],
    }
}

fn branches(m: &syn::ExprMatch, namespace: &str, forms: &mut Forms) {
    for arm in &m.arms {
        for suffix in route(&arm.pat) {
            let path = format!("{namespace} {suffix}");
            if let Expr::Match(nested) = &*arm.body {
                branches(nested, &path, forms);
            }
            forms.insert(path);
        }
    }
}

struct Collector<'a> {
    paths: &'a Forms,
    function: String,
    forms: &'a mut Forms,
}

fn guarded(guard: Option<&Expr>, path: &str) -> bool {
    match guard {
        Some(Expr::Binary(b)) if matches!(&*b.left, Expr::Path(p) if (p.path.is_ident("cmd") || p.path.is_ident("command"))) => {
            match (literal(&b.right), &b.op) {
                (Some(cmd), BinOp::Eq(_)) => path.split_whitespace().any(|part| part == cmd),
                (Some(cmd), BinOp::Ne(_)) => path.split_whitespace().all(|part| part != cmd),
                _ => true,
            }
        }
        Some(Expr::Path(p)) if p.path.is_ident("serve") => path == "serve",
        _ => true,
    }
}

impl Collector<'_> {
    fn option(&mut self, flag: &str, value: bool, guard: Option<&Expr>) {
        if !flag.starts_with('-')
            || flag == "--"
            || flag.len() < 2
            || !flag[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return;
        }
        let argument = if value { " VALUE" } else { "" };
        let method = self.function.trim_end_matches("_cmd");
        let owns = |path: &str| {
            path.split_whitespace()
                .any(|w| w == method || method.starts_with(&format!("{w}_")))
        };
        let has_owner =
            !matches!(method, "run" | "parse" | "new") && self.paths.iter().any(|p| owns(p));
        for path in self.paths {
            if (!has_owner || owns(path)) && guarded(guard, path) {
                self.forms.insert(format!("{path} {flag}{argument}"));
            }
        }
    }
}

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
        if m.ident != "tests" {
            visit::visit_item_mod(self, m);
        }
    }
    fn visit_item_fn(&mut self, f: &'ast ItemFn) {
        self.function = f.sig.ident.to_string();
        visit::visit_item_fn(self, f);
    }
    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        self.function = f.sig.ident.to_string();
        visit::visit_impl_item_fn(self, f);
    }
    fn visit_arm(&mut self, arm: &'ast Arm) {
        fn flag(pat: &Pat) -> Option<String> {
            match pat {
                Pat::Lit(l) => match &l.lit {
                    Lit::Str(s) => Some(s.value()),
                    _ => None,
                },
                _ => None,
            }
        }
        let flags = match &arm.pat {
            Pat::Or(p) => p.cases.iter().filter_map(flag).collect(),
            p => flag(p).into_iter().collect::<Vec<_>>(),
        };
        for s in flags {
            if s.starts_with('-') {
                let mut takes = TakesValue(false);
                takes.visit_expr(&arm.body);
                self.option(&s, takes.0, arm.guard.as_ref().map(|(_, e)| &**e));
            }
        }
        visit::visit_arm(self, arm);
    }
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "take" || call.method == "flag" {
            if let Some(flag) = call.args.first().and_then(literal) {
                self.option(&flag, call.method == "take", None);
            }
        }
        visit::visit_expr_method_call(self, call);
    }
}

struct TakesValue(bool);
impl<'ast> Visit<'ast> for TakesValue {
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(p) = &*call.func {
            self.0 |= ["val", "value", "path"]
                .iter()
                .any(|name| p.path.is_ident(name));
        }
        visit::visit_expr_call(self, call);
    }
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.0 |= call.method == "next" || call.method == "value";
        visit::visit_expr_method_call(self, call);
    }
}

/// The root vocabulary comes from the h2 dispatcher. In particular this
/// excludes prose in the root help and commands unavailable in this binary.
pub(super) fn roots(source: &syn::File) -> Forms {
    #[derive(Default)]
    struct Roots(Forms);

    fn pattern(pat: &Pat, out: &mut Forms) {
        match pat {
            Pat::Lit(p) => {
                if let Lit::Str(s) = &p.lit {
                    let s = s.value();
                    if verb(&s) {
                        out.insert(s);
                    }
                }
            }
            Pat::Or(p) => p.cases.iter().for_each(|p| pattern(p, out)),
            Pat::Tuple(p) => {
                if let Some(p) = p.elems.first() {
                    pattern(p, out);
                }
            }
            _ => {}
        }
    }
    fn discriminator(expr: &Expr) -> bool {
        match expr {
            Expr::Path(p) => p.path.is_ident("cmd") || p.path.is_ident("command"),
            Expr::MethodCall(m) => {
                matches!(m.method.to_string().as_str(), "as_str" | "as_deref")
                    && discriminator(&m.receiver)
            }
            Expr::Tuple(t) => t.elems.first().is_some_and(discriminator),
            _ => false,
        }
    }
    impl<'ast> Visit<'ast> for Roots {
        fn visit_expr_binary(&mut self, b: &'ast syn::ExprBinary) {
            if matches!(b.op, BinOp::Eq(_)) && discriminator(&b.left)
                && let Some(cmd) = literal(&b.right).or_else(|| match &*b.right {
                    Expr::Call(c) if matches!(&*c.func, Expr::Path(p) if p.path.is_ident("Some")) => c.args.first().and_then(literal),
                    _ => None
                })
            { self.0.insert(cmd); }
            visit::visit_expr_binary(self, b);
        }
        fn visit_expr_match(&mut self, m: &'ast syn::ExprMatch) {
            if discriminator(&m.expr) {
                for arm in &m.arms {
                    pattern(&arm.pat, &mut self.0);
                }
            }
            visit::visit_expr_match(self, m);
        }
        fn visit_macro(&mut self, m: &'ast syn::Macro) {
            if m.path.is_ident("matches") {
                let _ =
                    m.parse_body_with(|input: syn::parse::ParseStream<'_>| -> syn::Result<()> {
                        let expr = input.parse::<Expr>()?;
                        input.parse::<syn::Token![,]>()?;
                        let pat = Pat::parse_multi_with_leading_vert(input)?;
                        if discriminator(&expr) {
                            pattern(&pat, &mut self.0);
                        }
                        Ok(())
                    });
            }
        }
    }
    let mut roots = Roots::default();
    for item in &source.items {
        if let syn::Item::Fn(f) = item
            && (f.sig.ident == "main" || f.sig.ident == "desktop_command")
        {
            roots.visit_block(&f.block);
        }
    }
    roots.0
}
