//! A Halo 3 mission's own scripts as text, and every builtin they call with
//! how often, in how many missions, and whether Halo 2 has one of that name.
//! Nothing of it belongs in the repository.
//!
//! ```text
//! cargo run -p h3-convert --example h3_script_text -- disc/halo3.iso disc/halo2.iso OUT-FOLDER
//! ```
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::PathBuf;

use h3_map::campaign::scripts::{Expr, Kind, Program};
use h3_map::{campaign, disc};

#[derive(Default)]
struct Use {
    calls: usize,
    maps: BTreeSet<String>,
    shapes: BTreeSet<String>,
}

fn text(e: &Expr, p: &Program, deep: usize, out: &mut String) {
    let name = e.name.as_deref();
    match e.kind {
        Kind::Builtin | Kind::Call(_) => {
            let break_up = e.args.len() > 1 && matches!(name, Some("begin" | "if" | "cond" | "begin_random"));
            write!(out, "({}", name.unwrap_or("?")).unwrap();
            for a in &e.args {
                if break_up {
                    write!(out, "\n{}", "  ".repeat(deep + 1)).unwrap();
                } else {
                    out.push(' ');
                }
                text(a, p, deep + 1, out);
            }
            out.push(')');
        }
        Kind::Script(i) => out.push_str(&p.scripts[i].name),
        Kind::Global(i) => out.push_str(&p.globals[i].name),
        Kind::External(_) | Kind::Parameter(_) => out.push_str(name.unwrap_or("?")),
        Kind::Literal(raw) => match (e.ty, name) {
            ("boolean", _) => out.push_str(if raw >> 24 != 0 { "true" } else { "false" }),
            ("short", _) => write!(out, "{}", (raw >> 16) as i16).unwrap(),
            ("long", _) => write!(out, "{}", raw as i32).unwrap(),
            ("real", _) => write!(out, "{}", f32::from_bits(raw)).unwrap(),
            (_, Some(name)) => write!(out, "{name:?}").unwrap(),
            (ty, None) => write!(out, "<{ty} {raw:#x}>").unwrap(),
        },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [h3, h2, out] = args.as_slice() else {
        panic!("usage: h3_script_text HALO3.ISO HALO2.ISO OUT-FOLDER");
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(h2).unwrap())).unwrap();
    let e = iso.find("default.xbe").unwrap();
    let mut catalog = hs::Catalog::from_xbe(&xbe::Xbe::parse(&iso.read(&e).unwrap()).unwrap()).unwrap();
    for e in iso.entries().unwrap() {
        let f = e.path.rsplit('/').next().unwrap();
        if f.ends_with(".map") && f.as_bytes()[0].is_ascii_digit() {
            let mut m = map::Map::from_reader(Cursor::new(iso.read(&e).unwrap())).unwrap();
            catalog.observe(&hs::Scenario::read(&mut m).unwrap()).unwrap();
        }
    }
    let catalog = catalog.with_host_builtins();
    let known: BTreeSet<&str> = catalog.functions().iter().filter_map(|f| f.name()).collect();
    println!("Halo 2: {} builtins, {} named", catalog.functions().len(), known.len());
    let image = || File::open(h3).map(BufReader::new);
    let mut uses: BTreeMap<String, Use> = BTreeMap::new();
    for entry in campaign::inventory(image().unwrap()).unwrap() {
        let stem = entry.info.scenario.clone();
        let mut set = disc::open_set(image, &stem).unwrap();
        let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
        let p = match Program::read(&mission.scenario.root) {
            Ok(p) => p,
            Err(why) => {
                println!("{stem}: {why}");
                continue;
            }
        };
        let mut src = String::new();
        for g in &p.globals {
            write!(src, "(global {} {} ", g.root.ty, g.name).unwrap();
            text(&g.root, &p, 0, &mut src);
            src.push_str(")\n");
        }
        for s in &p.scripts {
            let params: Vec<String> = s.parameters.iter().map(|(n, t)| format!("({t} {n})")).collect();
            write!(src, "\n(script {} {} {} ({})\n  ", s.schedule.unwrap_or("?"), s.root.ty, s.name, params.join(" ")).unwrap();
            text(&s.root, &p, 1, &mut src);
            src.push_str(")\n");
        }
        let mut calls = 0;
        for e in p.scripts.iter().chain(&p.globals).flat_map(|d| d.root.walk()) {
            if e.kind == Kind::Builtin {
                calls += 1;
                let u = uses.entry(e.name.clone().unwrap()).or_default();
                u.calls += 1;
                u.maps.insert(stem.clone());
                let args: Vec<&str> = e.args.iter().map(|a| a.ty).collect();
                if args.len() < 8 {
                    u.shapes.insert(format!("{}({})", e.ty, args.join(" ")));
                }
            }
        }
        println!("{stem}: {} scripts, {} globals, {calls} calls, {} bytes", p.scripts.len(), p.globals.len(), src.len());
        std::fs::write(out.join(format!("{stem}.hsc")), src).unwrap();
    }
    let mut rows: Vec<_> = uses.iter().collect();
    rows.sort_by_key(|(_, u)| std::cmp::Reverse(u.calls));
    let mut table = String::from("builtin\tcalls\tmissions\thalo2\tshapes\n");
    let (mut all, mut have) = (0, 0);
    for (name, u) in rows {
        let there = known.contains(name.as_str());
        all += u.calls;
        have += if there { u.calls } else { 0 };
        let shapes: Vec<&str> = u.shapes.iter().take(3).map(String::as_str).collect();
        writeln!(table, "{name}\t{}\t{}\t{}\t{}", u.calls, u.maps.len(), if there { "yes" } else { "no" }, shapes.join(" | ")).unwrap();
    }
    std::fs::write(out.join("calls.tsv"), table).unwrap();
    println!("{have} of {all} calls are of a name Halo 2 has");
}
