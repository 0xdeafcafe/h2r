//! `h2 ghidra export`: everything the repository knows about the retail
//! image, as one deterministic JSON file `scripts/ghidra-scripts/ApplyH2Knowledge.java`
//! reads (docs/apps/cli/ghidra.md).
//!
//! The pieces come from where the repo already keeps them: function starts
//! and ends from `analyze`, names, signatures and docs from
//! `guest_layout::points`, the Rust owner of each address from the boot
//! plans (`boot::registration::plan_facts`), prune state from the lift's
//! keep set, XDK names from `symbols`, structure layouts from the sources
//! (`scan`) and the tag definitions, and the docs headings that cite an
//! address.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use guest_layout::points::{self, Loc, Point, Sig};
use serde::Serialize;

use super::scan::{self, DocRow, Field, StructRow};

/// Bumped when a field of the JSON changes meaning or is removed.
pub const VERSION: u32 = 1;

#[derive(Debug, Default, Serialize)]
pub struct Knowledge {
    pub version: u32,
    /// What this export could not include, and why.
    pub notes: Vec<String>,
    pub functions: Vec<Function>,
    pub points: Vec<PointRow>,
    pub owners: Vec<Owner>,
    pub libraries: Vec<Library>,
    pub labels: Vec<Label>,
    pub structs: Vec<StructRow>,
    pub tags: Vec<StructRow>,
    pub docs: Vec<DocRow>,
}

/// A function start `analyze` found.
#[derive(Debug, Serialize)]
pub struct Function {
    pub start: u32,
    /// One past the last byte of the function's control flow (`start` when
    /// the analyser built none).
    pub end: u32,
    pub section: String,
    /// How the analyser found it (`Call`, `DataPointer`, ...).
    pub source: String,
    /// `kept` in the lift, or `dropped` (a replaced entry's body, and what
    /// only it reaches).
    pub prune: &'static str,
    /// The replaced entries a dropped function goes with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dropped_by: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arg {
    pub name: String,
    /// `eax`, `al`, `ecx`, `edx`, `ebx`, `esi`, `edi`, `xmm0`, `ax`,
    /// `xmm5`, or `stack N` (the N-th dword at `[esp + 4 + 4N]` at entry).
    pub loc: String,
}

/// A named point of `guest_layout::points`, or an adapter's function.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PointRow {
    pub addr: u32,
    pub name: String,
    /// Other names at the address.
    pub aliases: Vec<String>,
    /// `function` (a function start), or `site` (an instruction boundary
    /// inside a function).
    pub kind: &'static str,
    /// Whether the calling convention has been read (`args`, `ret` and `pop`
    /// mean something).
    pub sig_read: bool,
    pub args: Vec<Arg>,
    /// Where the result is, when there is one.
    pub ret: Option<String>,
    /// Bytes the callee pops (`ret n`).
    pub pop: u16,
    pub hot: bool,
    /// `required` or `optional`.
    pub class: &'static str,
    /// The page that records the evidence.
    pub doc: String,
}

/// What stands in for the original code at an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Owner {
    pub addr: u32,
    pub point: String,
    pub feature: String,
    pub label: String,
    /// A hook kind, `tick_*`, `render_row`, `replaces_guest_at`,
    /// `host_answer` or `data_word`.
    pub kind: String,
    /// The hook is marked `replaces_guest`.
    pub replaces_guest: bool,
    /// The function is left out of the lift: replaced in every boot profile.
    pub replaced: bool,
    /// `crates/...rs:line` of the builder call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// `window`, `playback`, `host`.
    pub profiles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Library {
    pub addr: u32,
    pub name: String,
    /// `D3D8`, `DSound`, `Xapi`, ...
    pub library: String,
    pub xdk_version: u16,
    pub ltcg: bool,
    /// `Function`, `Internal` or `Variable`.
    pub kind: String,
}

/// A named address in data (or a code address a constant names).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Label {
    pub name: String,
    pub addr: u32,
    /// `global` (a `guest_layout::global` entry) or `const`.
    pub kind: &'static str,
    /// The page, or the constant's own comment.
    pub doc: String,
    pub source: String,
    /// `code`, `data` or empty (no image to look in).
    pub region: &'static str,
}

fn loc_text(l: Loc) -> String {
    match l {
        Loc::Eax => "eax".into(),
        Loc::Al => "al".into(),
        Loc::Ecx => "ecx".into(),
        Loc::Edx => "edx".into(),
        Loc::Ebx => "ebx".into(),
        Loc::Esi => "esi".into(),
        Loc::Edi => "edi".into(),
        Loc::Xmm0 => "xmm0".into(),
        Loc::Ax => "ax".into(),
        Loc::Xmm5 => "xmm5".into(),
        Loc::Stack(n) => format!("stack {n}"),
    }
}

fn point_row(p: &Point) -> PointRow {
    let (kind, sig_read, args, ret, pop) = match p.sig {
        Sig::Site => ("site", false, Vec::new(), None, 0),
        Sig::Opaque => ("function", false, Vec::new(), None, 0),
        Sig::Fn { args, ret, pop } => (
            "function",
            true,
            args.iter().map(|(n, l)| Arg { name: (*n).to_owned(), loc: loc_text(*l) }).collect(),
            ret.map(loc_text),
            pop,
        ),
    };
    PointRow {
        addr: p.base,
        name: p.name.to_owned(),
        aliases: Vec::new(),
        kind,
        sig_read,
        args,
        ret,
        pop,
        hot: p.hot,
        class: match p.class {
            points::Class::Required => "required",
            points::Class::Optional => "optional",
        },
        doc: p.doc.to_owned(),
    }
}

/// Adds `row` at its address: the first name stays, later ones are aliases.
fn add_point(rows: &mut BTreeMap<u32, PointRow>, row: PointRow) {
    match rows.get_mut(&row.addr) {
        None => {
            rows.insert(row.addr, row);
        }
        Some(have) if have.name == row.name => {
            if !have.sig_read && row.sig_read {
                *have = PointRow { aliases: std::mem::take(&mut have.aliases), ..row };
            }
        }
        Some(have) => {
            if !have.aliases.contains(&row.name) {
                have.aliases.push(row.name);
                have.aliases.sort();
            }
        }
    }
}

/// The group's tag layout and its nested structs, children first.
fn tag_structs(name: &str, source: &str, d: &tags::defs::StructDef, out: &mut Vec<StructRow>) {
    use tags::defs::Kind;
    let mut fields = Vec::new();
    for f in &d.fields {
        let child = format!("{name}_{}", f.name);
        let int = |bytes: u8, signed: bool| format!("{}{}", if signed { 'i' } else { 'u' }, u32::from(bytes) * 8);
        let (ty, count, size, of): (String, u32, u32, Option<String>) = match &f.kind {
            Kind::Text { len } => ("u8".into(), *len, *len, None),
            Kind::Int { bytes, signed, count } => (int(*bytes, *signed), *count, u32::from(*bytes) * count, None),
            Kind::Float { count } => ("f32".into(), *count, 4 * count, None),
            Kind::Enum { bytes, .. } | Kind::Flags { bytes, .. } => (int(*bytes, false), 1, u32::from(*bytes), None),
            Kind::StringId | Kind::Raw | Kind::RawSize { .. } | Kind::Word | Kind::NodeData => {
                ("u32".into(), 1, 4, None)
            }
            Kind::TagRef { .. } => ("ref".into(), 1, 8, None),
            Kind::Datum { .. } => ("datum".into(), 1, 4, None),
            Kind::Bsp => ("bytes".into(), 12, 12, None),
            Kind::Data { .. } => ("data".into(), 1, 8, None),
            Kind::Block(c) => {
                tag_structs(&child, source, c, out);
                ("block".into(), 1, 8, Some(child))
            }
            Kind::Struct(c) => {
                tag_structs(&child, source, c, out);
                ("struct".into(), 1, c.size, Some(child))
            }
            Kind::Unknown { len, .. } | Kind::Pad { len } => ("bytes".into(), *len, *len, None),
        };
        fields.push(Field { offset: f.offset, name: f.name.clone(), ty, count, size, of, text: f.meaning.clone() });
    }
    out.push(StructRow { name: name.to_owned(), size: d.size, source: source.to_owned(), fields });
}

/// The pieces that need no image and no boot plan: the points, labels,
/// structures, tag layouts and docs headings.
pub fn collect_static(repo: &Path) -> Knowledge {
    let mut k = Knowledge { version: VERSION, ..Knowledge::default() };
    let mut rows: BTreeMap<u32, PointRow> = BTreeMap::new();
    for p in points::ALL {
        add_point(&mut rows, point_row(p));
    }
    for (p, _) in guest_layout::point_shapes::DECLARED {
        add_point(&mut rows, point_row(p));
    }
    // The overridable functions' adapters name functions the table may not.
    for o in guest_layout::abi::OVERRIDES {
        let p = Point::new(o.name, o.addr, Sig::Opaque, "docs/retail/engine-map/README.md");
        add_point(&mut rows, point_row(&p));
    }
    k.points = rows.into_values().collect();

    for g in guest_layout::global::GLOBALS {
        k.labels.push(Label {
            name: g.name.to_owned(),
            addr: g.base,
            kind: "global",
            doc: g.doc.to_owned(),
            source: "crates/hooking/guest-layout/src/global.rs".to_owned(),
            region: "",
        });
    }
    for c in scan::scan_consts(repo) {
        k.labels.push(Label { name: c.name, addr: c.addr, kind: "const", doc: c.doc, source: c.source, region: "" });
    }

    k.structs = scan::scan_structs(repo);
    let defs = tags::defs::Defs::builtin();
    for (group, d) in &defs.groups {
        let g = group.to_string();
        let name = format!("tag_{}", g.trim_end_matches('_').replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
        tag_structs(&name, &format!("crates/formats/tag-defs-data/defs/{g}.txt"), d, &mut k.tags);
    }
    k.docs = scan::scan_docs(repo);
    finish(&mut k);
    k
}

/// Adds the boot plans' hooks as owners, the points they name, and the host
/// layers' answers.
pub fn add_plan(
    k: &mut Knowledge,
    facts: &boot::registration::PlanFacts,
    host: &BTreeMap<u32, emit::pruned::Root>,
) {
    let mut rows: BTreeMap<u32, PointRow> = k.points.drain(..).map(|r| (r.addr, r)).collect();
    for p in &facts.points {
        add_point(&mut rows, point_row(p));
    }
    k.points = rows.into_values().collect();
    for h in &facts.hooks {
        k.owners.push(Owner {
            addr: h.addr,
            point: h.point.to_owned(),
            feature: h.feature.to_owned(),
            label: h.label.to_owned(),
            kind: h.kind.clone(),
            replaces_guest: h.replaces_guest,
            replaced: facts.replaced.entries.contains_key(&h.addr),
            source: h.source.clone(),
            profiles: h.profiles.iter().map(|s| (*s).to_owned()).collect(),
        });
    }
    for (addr, root) in host {
        k.owners.push(Owner {
            addr: *addr,
            point: root.point.clone(),
            feature: root.feature.clone(),
            label: String::new(),
            kind: if root.feature == format!("{}data", emit::pruned::HOST_PREFIX) { "data_word" } else { "host_answer" }.to_owned(),
            replaces_guest: false,
            replaced: false,
            source: None,
            profiles: Vec::new(),
        });
    }
    finish(k);
}

/// Adds what needs the image: the function starts and ends, their prune
/// state, and the region each label sits in.
pub fn add_image(
    k: &mut Knowledge,
    x: &xbe::Xbe,
    a: &analyze::Analysis,
    replaced: &emit::pruned::Replaced,
) {
    let cfg = analyze::cfg::CfgBuilder::new(a, x);
    let keep = replaced.keep(x, a);
    for (&start, f) in &a.functions {
        let end = cfg
            .build(start)
            .and_then(|c| c.blocks.values().map(|b| b.end).max())
            .unwrap_or(start);
        let dropped = keep.dropped.get(&start);
        k.functions.push(Function {
            start,
            end,
            section: f.section.clone(),
            source: format!("{:?}", f.source),
            prune: if dropped.is_some() { "dropped" } else { "kept" },
            dropped_by: dropped.map(|d| d.by.iter().copied().collect()).unwrap_or_default(),
        });
    }
    for l in &mut k.labels {
        l.region = match x.sections.iter().find(|s| s.contains(l.addr)) {
            Some(s) if s.flags.executable() => "code",
            Some(_) => "data",
            None => "",
        };
    }
    finish(k);
}

/// Adds the XDK library functions `h2 symbols` identifies.
pub fn add_libraries(k: &mut Knowledge, r: &symbols::Report) {
    for m in &r.matches {
        k.libraries.push(Library {
            addr: m.va,
            name: m.name.clone(),
            library: m.library.to_owned(),
            xdk_version: m.xdk_version,
            ltcg: m.ltcg,
            kind: format!("{:?}", m.kind),
        });
    }
    finish(k);
}

/// Sorts every list and drops repeats, so the file is the same for the same
/// inputs.
pub fn finish(k: &mut Knowledge) {
    k.functions.sort_by_key(|f| f.start);
    k.functions.dedup_by_key(|f| f.start);
    k.points.sort_by(|a, b| (a.addr, &a.name).cmp(&(b.addr, &b.name)));
    k.owners.sort_by(|a, b| {
        (a.addr, &a.feature, &a.label, &a.kind, &a.source).cmp(&(b.addr, &b.feature, &b.label, &b.kind, &b.source))
    });
    k.owners.dedup();
    k.libraries.sort_by(|a, b| (a.addr, &a.name, &a.library).cmp(&(b.addr, &b.name, &b.library)));
    k.libraries.dedup();
    k.labels.sort_by(|a, b| (a.addr, &a.name, a.kind).cmp(&(b.addr, &b.name, b.kind)));
    k.labels.dedup();
    k.structs.sort_by(|a, b| a.name.cmp(&b.name));
    k.tags.sort_by(|a, b| a.name.cmp(&b.name));
    k.tags.dedup_by(|a, b| a.name == b.name);
    let mut seen = BTreeSet::new();
    k.notes.retain(|n| seen.insert(n.clone()));
    k.notes.sort();
}

/// The file's text: pretty JSON, a newline at the end.
pub fn to_json(k: &Knowledge) -> String {
    let mut s = serde_json::to_string_pretty(k).expect("the knowledge serialises");
    s.push('\n');
    s
}
