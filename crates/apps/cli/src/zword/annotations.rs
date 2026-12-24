//! Merge annotations by guest address. Zword keeps one name and comment per
//! kind at an address, so importing independent rows would lose aliases.

use std::collections::BTreeMap;
use std::fmt::Write;

use super::export::{Knowledge, PointRow};

#[derive(Default)]
struct Row<'a> {
    name: &'a str,
    function: bool,
    notes: Vec<String>,
}

impl<'a> Row<'a> {
    fn suggest(&mut self, name: &'a str) {
        let generated = ["FUN_", "sub_", "loc_", "DAT_"].iter().any(|&prefix| {
            name.strip_prefix(prefix).is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_hexdigit()))
        });
        if self.name.is_empty() && !generated {
            self.name = name;
        }
    }
}

fn describe_point(p: &PointRow) -> String {
    let mut text = format!("{} {}", p.kind, p.name);
    if p.sig_read {
        let args = p.args.iter().map(|a| format!("{}@{}", a.name, a.loc)).collect::<Vec<_>>();
        write!(text, "({}) -> {}, pop {}", args.join(", "), p.ret.as_deref().unwrap_or("void"), p.pop).unwrap();
    }
    if !p.aliases.is_empty() {
        write!(text, " aka {}", p.aliases.join(", ")).unwrap();
    }
    if !p.doc.is_empty() {
        write!(text, " {}", p.doc).unwrap();
    }
    text
}

// One physical line per address, even for notes copied from source comments.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace(['\n', '\r'], " ").replace('"', "\"\""))
}

/// Emit the address/name/comment/kind columns of Zword's CSV. A CFG's last
/// reachable instruction need not be the end of a contiguous function, so
/// leave the optional end column out. Register locations stay in comments
/// to preserve the calling convention.
pub(super) fn annotations(k: &Knowledge, names: &BTreeMap<u32, String>) -> String {
    let mut rows = BTreeMap::<u32, Row>::new();
    // In descending priority. The export sorts ties within each source.
    for (&addr, name) in names {
        let row = rows.entry(addr).or_default();
        row.suggest(name);
        row.function = true;
    }
    for p in &k.points {
        let row = rows.entry(p.addr).or_default();
        row.suggest(&p.name);
        for alias in &p.aliases {
            row.suggest(alias);
        }
        row.function |= p.kind == "function";
        row.notes.push(describe_point(p));
    }
    for lib in &k.libraries {
        let row = rows.entry(lib.addr).or_default();
        row.suggest(&lib.name);
        row.function |= lib.kind != "Variable";
        row.notes.push(format!("XDK {} {} {}", lib.xdk_version, lib.library, lib.name));
    }
    for kind in ["global", "const"] {
        for label in k.labels.iter().filter(|l| l.kind == kind) {
            let row = rows.entry(label.addr).or_default();
            row.suggest(&label.name);
            let text = format!("{kind} {} {} {}", label.name, label.source, label.doc);
            row.notes.push(text.trim_end().to_owned());
        }
    }
    for h in &k.owners {
        let row = rows.entry(h.addr).or_default();
        let mut text = format!("{} {} {}", h.kind, h.feature, h.point);
        if !h.label.is_empty() {
            write!(text, " {}", h.label).unwrap();
        }
        if let Some(source) = &h.source {
            write!(text, " {source}").unwrap();
        }
        row.notes.push(text);
    }
    for f in &k.functions {
        let row = rows.entry(f.start).or_default();
        row.function = true;
        let mut text = format!("{} {} {}", f.section, f.source, f.prune);
        for by in &f.dropped_by {
            write!(text, " {by:#010x}").unwrap();
        }
        row.notes.push(text);
    }
    for doc in &k.docs {
        for &addr in &doc.addrs {
            rows.entry(addr).or_default().notes.push(format!("{}:{} {}", doc.path, doc.line, doc.heading));
        }
    }
    let mut out = String::from("address,name,comment,kind\n");
    for (addr, mut row) in rows {
        if row.name.is_empty() && row.notes.is_empty() {
            continue;
        }
        let kind = if row.function { "function" } else { "global" };
        // Zword accepts display labels in comments but rejects spaces
        // and most punctuation in identifiers.
        let name = row.name.replace(|c: char| !c.is_alphanumeric() && !"_$.:@?~<>".contains(c), "_");
        if name != row.name && !row.notes.iter().any(|note| note.contains(row.name)) {
            row.notes.push(row.name.to_owned());
        }
        writeln!(out, "{addr:#010x},{},{},{kind}", quoted(&name), quoted(&row.notes.join(" | "))).unwrap();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zword::export::{Arg, Function, Label, Library, Owner};
    use crate::zword::scan::DocRow;

    #[test]
    fn keeps_display_labels_searchable_as_identifiers() {
        let names = BTreeMap::from([(0x12000, "scene exit".into())]);
        let csv = annotations(&Knowledge::default(), &names);
        assert!(csv.contains("\"scene_exit\",\"scene exit\",function"));
    }

    #[test]
    fn one_row_preserves_the_point_and_its_evidence_at_a_named_entry() {
        let addr = 0x12000;
        let mut k = Knowledge::default();
        k.points.push(PointRow {
            addr,
            name: "CHECK".into(),
            aliases: vec!["VERIFY".into()],
            kind: "function",
            sig_read: true,
            args: vec![Arg { name: "item".into(), loc: "ecx".into() }],
            ret: Some("al".into()),
            pop: 4,
            hot: true,
            class: "required",
            doc: "docs/README.md".into(),
        });
        k.functions.push(Function {
            start: addr,
            end: addr + 16,
            section: ".text".into(),
            source: "Call".into(),
            prune: "dropped",
            dropped_by: vec![0x13000],
        });
        k.owners.push(Owner {
            addr,
            point: "CHECK".into(),
            feature: "checks".into(),
            label: "verify".into(),
            kind: "tick".into(),
            replaces_guest: true,
            replaced: true,
            source: Some("crates/test.rs:19".into()),
            profiles: vec!["window".into()],
        });
        k.libraries.push(Library {
            addr,
            name: "TestLibraryCheck".into(),
            library: "Test".into(),
            xdk_version: 42,
            ltcg: false,
            kind: "Function".into(),
        });
        k.docs.push(DocRow {
            path: "docs/README.md".into(),
            line: 8,
            heading: "Look, \"here\"\nagain".into(),
            addrs: vec![addr],
        });
        let named = annotations(&k, &BTreeMap::from([(addr, "check_item".into())]));
        assert_eq!(named.lines().count(), 2);
        assert!(named.starts_with(
            "address,name,comment,kind\n0x00012000,\"check_item\",\"function CHECK(item@ecx) -> al, pop 4 aka VERIFY"
        ));
        assert!(named.contains("XDK 42 Test TestLibraryCheck"));
        assert!(named.contains("crates/test.rs:19"));
        assert!(named.contains("dropped 0x00013000"));
        assert!(named.ends_with("docs/README.md:8 Look, \"\"here\"\" again\",function\n"));
        assert!(annotations(&k, &BTreeMap::new()).contains("0x00012000,\"CHECK\","));
    }

    #[test]
    fn labels_prefer_globals_and_synthetic_names_do_not_replace_real_names() {
        let mut k = Knowledge::default();
        for (kind, name) in [("const", "A_CONST"), ("global", "STATE")] {
            k.labels.push(Label {
                addr: 0x22000,
                name: name.into(),
                kind,
                doc: String::new(),
                source: "test.rs".into(),
                region: "data",
            });
        }
        let names = BTreeMap::from([(0x12000, "helper".into()), (0x12300, "sub_00012300".into())]);
        assert_eq!(
            annotations(&k, &names),
            "address,name,comment,kind\n\
             0x00012000,\"helper\",\"\",function\n\
             0x00022000,\"STATE\",\"global STATE test.rs | const A_CONST test.rs\",global\n"
        );
    }
}
