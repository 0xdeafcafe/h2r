//! Index the usage tables beside the command parsers, including the commands
//! forwarded to h2-tools. Completion never executes a candidate command.
use std::{collections::BTreeSet, env, fs, path::Path};
use syn::{Expr, Item, Lit};

mod completion_dispatch;

type Forms = BTreeSet<String>;

fn literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(e) => match &e.lit {
            Lit::Str(s) => Some(s.value()),
            _ => None,
        },
        _ => None,
    }
}

/// Usage tables have absolute invocations, indented rows under <command>,
/// and option lists continued on the following line. The right-hand column
/// describes a form and is never part of its grammar.
fn usage(text: &str, fragment: Option<&str>, forms: &mut Forms) {
    let mut group = fragment.map(str::to_owned);
    let mut row = String::new();
    for line in text.lines().chain(std::iter::once("")) {
        let indent = line.len() - line.trim_start().len();
        let line = line.trim();
        let line = line.strip_prefix("usage: ").unwrap_or(line);
        let absolute = line.strip_prefix("h2 ");
        let relative = group.is_some()
            && (indent == 2 || indent == 4)
            && line.starts_with(|c: char| c.is_ascii_lowercase())
            && !line.starts_with("common:");
        if absolute.is_none() && !relative {
            if (line.starts_with("[--") || line.starts_with("| --")) && !row.is_empty() {
                row.push(' ');
                row.push_str(line);
            } else if !row.is_empty() {
                forms.insert(std::mem::take(&mut row));
            }
            continue;
        }
        if !row.is_empty() {
            forms.insert(std::mem::take(&mut row));
        }
        let syntax = absolute.unwrap_or(line);
        // In some absolute forms whitespace aligns the first argument.
        let syntax = syntax
            .split_once("  ")
            .map_or(syntax.to_owned(), |(left, right)| {
                let right = right.trim_start();
                if right.starts_with(['<', '[', '-']) {
                    format!("{left} {}", right.split("  ").next().unwrap_or(right))
                } else {
                    left.to_owned()
                }
            });
        if absolute.is_some() {
            if let Some((prefix, _)) = ["<command>", "<tool>", "<call>", "<what>"]
                .iter()
                .find_map(|marker| syntax.split_once(*marker))
            {
                group = Some(prefix.trim().to_owned());
            }
            row = syntax;
        } else {
            row = format!("{} {syntax}", group.as_deref().unwrap_or(""))
                .trim()
                .to_owned();
        }
    }
}

fn items(path: &Path, list: &[Item], forms: &mut Forms, method_group: Option<&str>) {
    for item in list {
        match item {
            Item::Const(c) if c.ident.to_string().contains("USAGE") => {
                if let Some(s) = literal(&c.expr) {
                    let fragment = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .filter(|s| s.starts_with("agent_"))
                        .map(|_| "agent");
                    usage(&s, fragment, forms);
                }
            }
            Item::Const(c) if c.ident == "FORMS" || c.ident == "TOOLS" => {
                let Expr::Reference(r) = &*c.expr else {
                    continue;
                };
                let Expr::Array(a) = &*r.expr else { continue };
                for expr in &a.elems {
                    if let Expr::Tuple(pair) = expr {
                        if let Some(s) = pair.elems.first().and_then(literal) {
                            for form in s.split(" | ") {
                                forms.insert(format!("studio {form}"));
                            }
                        }
                    } else if let Some(s) = literal(expr) {
                        forms.insert(s);
                    }
                }
            }
            Item::Mod(m) if m.ident == "method" => {
                if let Some((_, methods)) = &m.content {
                    items(path, methods, forms, method_group);
                }
            }
            Item::Const(c) if method_group.is_some() => {
                if let Some(s) = literal(&c.expr)
                    && s.contains('.')
                    && !s.contains(char::is_whitespace)
                {
                    forms.insert(format!("{} {s}", method_group.unwrap()));
                }
            }
            _ => {}
        }
    }
}

fn read(path: &Path, forms: &mut Forms, method_group: Option<&str>) {
    println!("cargo:rerun-if-changed={}", path.display());
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            let child = entry.unwrap().path();
            if child.is_dir() || child.extension().is_some_and(|s| s == "rs") {
                read(&child, forms, method_group);
            }
        }
        return;
    }
    let source = fs::read_to_string(path).unwrap();
    if !["USAGE", "const FORMS:", "const TOOLS:", "pub mod method"]
        .iter()
        .any(|s| source.contains(s))
    {
        return;
    }
    let ast = syn::parse_file(&source).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut local = Forms::new();
    items(path, &ast.items, &mut local, method_group);
    // Main's table delegates to independent modules with their own parser.
    if method_group.is_none() && path.file_name().is_some_and(|s| s != "main.rs") {
        completion_dispatch::collect(&ast, &local, forms);
    }
    forms.extend(local);
}

fn main() {
    if env::var_os("CARGO_FEATURE_DESKTOP").is_none() {
        return;
    }
    let out = env::var_os("OUT_DIR").unwrap();
    let mut forms = Forms::new();
    read(Path::new("src"), &mut forms, None);
    // The command crates hold most commands' usage tables (docs/dev/crate-structure.md).
    for krate in ["cmd", "cmd-h1", "cmd-host", "cmd-live", "cmd-drive", "cmd-dev"] {
        read(&Path::new("..").join(krate).join("src"), &mut forms, None);
    }
    // `main.rs` declares the tools' modules. Watch it and the completion
    // inputs individually so the tools' implementation-only edits can leave
    // h2 fresh. Sound and animation keep their usage literals in *_usage.rs.
    for entry in fs::read_dir("../h2-tools/src").unwrap() {
        let path = entry.unwrap().path();
        if matches!(
            path.file_name().and_then(|s| s.to_str()),
            Some("anim.rs" | "sound.rs")
        ) {
            continue;
        }
        if path.is_dir() || path.extension().is_some_and(|s| s == "rs") {
            read(&path, &mut forms, None);
        }
    }
    read(Path::new("../../tools/perf-cli/src/usage.rs"), &mut forms, None);
    read(
        Path::new("../studio-proto/src/lib.rs"),
        &mut forms,
        Some("studio"),
    );
    read(Path::new("../studio-proto/src/short.rs"), &mut forms, None);
    read(
        Path::new("../../extensions/agent-proto/src"),
        &mut forms,
        Some("agent"),
    );
    let ast = syn::parse_file(&fs::read_to_string("src/main.rs").unwrap()).unwrap();
    let mut roots = completion_dispatch::roots(&ast);
    read(Path::new("src/tools.rs"), &mut roots, None);
    forms.retain(|form| {
        form.split_whitespace()
            .next()
            .is_some_and(|cmd| roots.contains(cmd))
    });
    forms.extend(roots);
    let forms = forms.into_iter().collect::<Vec<_>>();
    fs::write(
        Path::new(&out).join("completion_forms.rs"),
        format!("&{forms:?}"),
    )
    .unwrap();
}
