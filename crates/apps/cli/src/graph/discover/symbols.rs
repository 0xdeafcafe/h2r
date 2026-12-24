//! Optional address annotations. A label never creates a function or a root.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};

#[derive(Default)]
pub(super) struct Symbol {
    pub module: String,
    pub name: String,
    pub labels: BTreeSet<String>,
}

pub(super) type Symbols = BTreeMap<u32, Symbol>;

pub(super) fn read(dir: &Path, names: &BTreeMap<u32, String>) -> Result<Symbols> {
    let table = |file: &str| {
        let path = dir.join(file);
        fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    };
    let symbols = parse(&table("functions.tsv")?, &table("labels.tsv")?)?;
    ensure!(
        names.len() == symbols.len() && symbols.iter().all(|(a, s)| names.get(a) == Some(&s.name)),
        "symbol table addresses or function names disagree with names.tsv"
    );
    Ok(symbols)
}

/// Calls `add` with each row's address and fields. Rows are strict: no blank
/// lines, exactly `N` fields, and a bare hexadecimal address (an optional
/// single `0x` prefix) that fits in 32 bits.
fn rows<'a, const N: usize>(
    text: &'a str,
    header: &str,
    mut add: impl FnMut(u32, [&'a str; N]) -> Result<()>,
) -> Result<()> {
    let mut lines = text.lines();
    ensure!(lines.next() == Some(header), "expected table header {header:?}");
    for (i, row) in lines.enumerate() {
        let line = i + 2;
        let fields: [&str; N] = row
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .ok()
            .with_context(|| format!("line {line} needs {N} fields"))?;
        let digits = fields[0].strip_prefix("0x").unwrap_or(fields[0]);
        ensure!(
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()),
            "bad address {:?} at line {line}",
            fields[0]
        );
        let addr = u32::from_str_radix(digits, 16).with_context(|| format!("bad address at line {line}"))?;
        add(addr, fields).with_context(|| format!("line {line}"))?;
    }
    Ok(())
}

fn parse(functions: &str, labels: &str) -> Result<Symbols> {
    let mut result = Symbols::new();
    // Declared alias count per function row, and every function label row
    // seen at its address (identical names count each time).
    let mut declared = BTreeMap::<u32, usize>::new();
    let mut raw = BTreeMap::<u32, usize>::new();
    rows(
        functions,
        "entry\tmodule\tname\taliases",
        |addr, [_, module, name, aliases]| {
            // A merged entry may have labels but no unambiguous Rust name.
            let count = aliases
                .parse::<usize>()
                .with_context(|| format!("bad alias count {aliases:?} at {addr:08x}"))?;
            let symbol = Symbol {
                module: module.into(),
                name: name.into(),
                ..Symbol::default()
            };
            ensure!(
                result.insert(addr, symbol).is_none(),
                "duplicate function at {addr:08x}"
            );
            declared.insert(addr, count);
            Ok(())
        },
    )
    .context("functions.tsv")?;
    rows(
        labels,
        "address\tsection\tscope\tkind\tsymbol\tobject",
        |addr, [_, _, _, kind, label, object]| {
            if kind == "function" {
                ensure!(!label.is_empty(), "empty function label at {addr:08x}");
                *raw.entry(addr).or_default() += 1;
                let symbol = result.entry(addr).or_default();
                if symbol.module.is_empty() {
                    let file = object
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    symbol.module = file.trim_end_matches(".obj").into();
                }
                symbol.labels.insert(label.to_owned());
            }
            Ok(())
        },
    )
    .context("labels.tsv")?;
    for (addr, count) in declared {
        let found = raw.get(&addr).copied().unwrap_or(0);
        ensure!(
            count == found,
            "functions.tsv declares {count} aliases at {addr:08x} but labels.tsv has {found} function labels"
        );
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: &str = "entry\tmodule\tname\taliases\n";
    const L: &str = "address\tsection\tscope\tkind\tsymbol\tobject\n";

    fn parse_err(f: &str, l: &str) -> String {
        format!("{:#}", parse(f, l).err().expect("expected an error"))
    }

    #[test]
    fn directory_addresses_and_names_match_names_tsv() {
        let dir = tempfile::tempdir().unwrap();
        // A merged entry has labels and a blank short name. A label with no
        // function row is still an address that names.tsv must list, blank.
        let functions = |name: &str| format!("{F}1\tm\t{name}\t1\n2\tm\t\t2\n");
        let labels = format!(
            "{L}1\t.text\tpublic\tfunction\ta\tm.obj\n2\t.text\tpublic\tfunction\tb\tm.obj\n\
             2\t.text\tstatic\tfunction\tc\tm.obj\n3\t.text\tstatic\tfunction\td\tm.obj\n"
        );
        fs::write(dir.path().join("labels.tsv"), labels).unwrap();
        let names = |rows: &[(u32, &str)]| rows.iter().map(|&(a, n)| (a, n.to_owned())).collect();
        let check = |name: &str, names: &BTreeMap<u32, String>| {
            fs::write(dir.path().join("functions.tsv"), functions(name)).unwrap();
            read(dir.path(), names)
        };
        let exact: BTreeMap<u32, String> = names(&[(1, "init"), (2, ""), (3, "")]);

        let symbols = check("init", &exact).unwrap();
        assert!(symbols[&2].name.is_empty());
        assert!(symbols[&3].name.is_empty());

        for rows in [
            &[(1, "init"), (2, "")][..],                 // address missing
            &[(1, "init"), (2, ""), (3, ""), (4, "")],   // extra address
            &[(1, "init"), (2, ""), (4, "")],            // same count, moved
            &[(1, "other"), (2, ""), (3, "")],           // another name
            &[(1, ""), (2, ""), (3, "")],                // name lost
            &[(1, "init"), (2, "merged"), (3, "")],      // blank name filled
        ] {
            let error = check("init", &names(rows)).err().expect("mismatch");
            assert!(error.to_string().contains("disagree with names.tsv"), "{rows:?}: {error:#}");
        }
        // names.tsv refuses padding and control characters, so a malformed
        // name here must fail the comparison rather than be cleaned up.
        for name in [" init", "init ", "in\u{1}it", ""] {
            let error = check(name, &exact).err().expect("malformed name");
            assert!(error.to_string().contains("disagree with names.tsv"), "{name:?}: {error:#}");
        }
    }

    #[test]
    fn aliases_stay_with_their_address_and_data_does_not_name_code() {
        let f = format!("{F}1\tm\tsame\t2\n2\tn\tsame\t0");
        let l = format!(
            "{L}1\t.text\tpublic\tfunction\ta\tm.obj\n1\t.text\tstatic\tfunction\tb\tm.obj\n\
             3\t.data\tstatic\tdata\tx\tx.obj\n4\t.text\tstatic\tfunction\tc\tdir\\Z.obj"
        );
        let s = parse(&f, &l).unwrap();
        assert_eq!(s[&1].labels.len(), 2);
        assert_eq!(s[&2].name, s[&1].name);
        assert!(!s.contains_key(&3));
        assert_eq!(s[&4].module, "z");
        assert!(parse(&format!("{f}\n1\tm\tagain\t1"), &l).is_err());
        assert!(parse(&f, "bad header").is_err());
    }

    #[test]
    fn identical_label_names_count_each_row_and_prefix_is_optional() {
        let f = format!("{F}0x10\tm\t\t2");
        let l = format!("{L}10\t.text\tpublic\tfunction\ta\tm.obj\n0x10\t.text\tstatic\tfunction\ta\tm.obj");
        let s = parse(&f, &l).unwrap();
        assert!(s[&0x10].name.is_empty());
        assert_eq!(s[&0x10].labels.len(), 1);
    }

    #[test]
    fn alias_counts_must_match_function_label_rows() {
        let l = format!("{L}1\t.text\tpublic\tfunction\ta\tm.obj\n1\t.text\tstatic\tdata\td\tm.obj");
        assert!(parse(&format!("{F}1\tm\tn\t1"), &l).is_ok());
        assert!(parse_err(&format!("{F}1\tm\tn\t2"), &l).contains("declares 2"));
        assert!(parse_err(&format!("{F}1\tm\tn\t0"), &l).contains("declares 0"));
        assert!(parse_err(&format!("{F}1\tm\tn\t1"), L).contains("has 0"));
    }

    #[test]
    fn malformed_rows_are_refused() {
        let l = format!("{L}1\t.text\tpublic\tfunction\ta\tm.obj");
        for f in [
            "1\tm\tn\t1".to_owned(),          // no header
            format!("{F}1\tm\tn"),            // too few fields
            format!("{F}1\tm\tn\t1\tx"),      // too many fields
            format!("{F}\tm\tn\t1"),          // empty address
            format!("{F}0x\tm\tn\t1"),        // prefix only
            format!("{F}+1\tm\tn\t1"),        // sign is not a digit
            format!("{F}zz\tm\tn\t1"),        // not hex
            format!("{F}100000000\tm\tn\t1"), // wider than 32 bits
            format!("{F}1\tm\tn\t-1"),        // bad alias count
            format!("{F}1\tm\tn\tx"),         // bad alias count
            format!("{F}1\tm\tn\t1\n"),       // a final newline is not a row
        ] {
            let ok = f.ends_with('\n');
            assert_eq!(parse(&f, &l).is_ok(), ok, "{f:?}");
        }
        let f = format!("{F}1\tm\tn\t1");
        assert!(parse(&f, &format!("{L}1\t.text\tpublic\tfunction\t\tm.obj")).is_err());
        assert!(parse(&f, &format!("{L}1\t.text\tpublic\tfunction")).is_err());
        assert!(parse(&f, &format!("{L}x\t.text\tpublic\tfunction\ta\tm.obj")).is_err());
        assert!(parse_err(&f, &format!("{L}x\t.text\tpublic\tfunction\ta\tm.obj")).contains("labels.tsv"));
        assert!(parse_err(&f, &format!("{L}\n")).contains("line 2"));
    }
}
