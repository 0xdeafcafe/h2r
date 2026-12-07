//! `h2 port plumb`: the static rewrite tool of hybrid porting
//! (docs/apps/cli/translated-tier.md, "The rewrite tool"). It turns a draft
//! port's plumbing (calls across the cut, guest calls, raw field access) into
//! the one form each kind has, and writes the registration rows lifted code
//! needs to enter the port. A site it cannot rewrite is reported by file and
//! line with the reason, never guessed.
//!
//! - [`rewrite`] holds the rules, over one file's text.
//! - [`layout`] reads the `layout!` views the field rule matches against.
//! - this module reads the inputs (the graph database, `ports/clusters.toml`,
//!   `ports/names.toml`), runs the rules over a cluster's files and prints
//!   the report.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_common::repo_root;
use cli_help::Help;
use guest_layout::points::{self, Sig};
use serde_json::json;

use crate::graph::model::{Model, Side};
use crate::graph::{brief, build};

pub mod layout;
pub mod rewrite;

use rewrite::{Ctx, Names, PointInfo, Row};

static HELP: Help = Help {
    name: "h2 port",
    usage: &["h2 port plumb CLUSTER [OPTIONS]"],
    summary: "Rewrite a draft port's plumbing into the form lifted code expects.",
    commands: &[("plumb <cluster>", "rewrite the cluster's port module in place and write its registration rows")],
    options: &[
        ("--check", "change nothing; exit 1 when a rewrite is pending"),
        ("--json", "print the report as JSON"),
        ("--db <FILE>", "the graph database (default: the one `h2 graph build` writes)"),
        ("--ports <DIR>", "the folder with clusters.toml and names.toml (default: ports/)"),
    ],
    sections: &[],
    examples: &["h2 port plumb 12", "h2 port plumb 12 --check --json"],
    see: &["docs/apps/cli/translated-tier.md"],
};

/// One `[[cluster]]` of `ports/clusters.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterSpec {
    pub id: u32,
    /// The port's directory (or file stem), relative to the repository.
    pub module: String,
    pub rust: bool,
}

/// The clusters of `ports/clusters.toml`:
///
/// ```toml
/// [[cluster]]
/// id = 12                       # or "c12"
/// module = "crates/engine/sim-objects/src/biped"
/// tier = "lifted"               # or "rust"
/// ```
pub fn parse_clusters(text: &str) -> Result<Vec<ClusterSpec>> {
    let v: toml::Value = toml::from_str(text).context("clusters.toml")?;
    let mut out = Vec::new();
    for c in v.get("cluster").and_then(|c| c.as_array()).into_iter().flatten() {
        let id = match c.get("id") {
            Some(toml::Value::Integer(i)) => u32::try_from(*i).context("cluster id")?,
            Some(toml::Value::String(s)) => crate::graph::analysis::cluster_id(s).with_context(|| format!("cluster id {s:?}"))?,
            _ => bail!("a [[cluster]] needs an id"),
        };
        let module = c.get("module").and_then(|m| m.as_str()).with_context(|| format!("cluster c{id} needs a module"))?;
        let rust = match c.get("tier").and_then(|t| t.as_str()).unwrap_or("lifted") {
            "rust" => true,
            "lifted" => false,
            t => bail!("cluster c{id}: tier {t:?} is neither lifted nor rust"),
        };
        out.push(ClusterSpec { id, module: module.to_owned(), rust });
    }
    Ok(out)
}

/// `ports/names.toml`:
///
/// ```toml
/// [functions]                   # guest functions with no point
/// "0x000c4410" = "UNIT_NEW_LOCAL"
/// [views]                       # view types, `fn.var` or `*.var`
/// "unit_step.unit" = "Unit"
/// ```
pub fn parse_names(text: &str) -> Result<Names> {
    let v: toml::Value = toml::from_str(text).context("names.toml")?;
    let mut n = Names::default();
    if let Some(t) = v.get("functions").and_then(|t| t.as_table()) {
        for (k, name) in t {
            let a = u32::from_str_radix(k.trim_start_matches("0x").trim_start_matches("0X"), 16).with_context(|| format!("function address {k:?}"))?;
            n.functions.insert(a, name.as_str().with_context(|| format!("name of {k}"))?.to_owned());
        }
    }
    if let Some(t) = v.get("views").and_then(|t| t.as_table()) {
        for (k, ty) in t {
            n.views.insert(k.clone(), ty.as_str().with_context(|| format!("view of {k}"))?.to_owned());
        }
    }
    Ok(n)
}

/// A point, as the rules read it.
pub fn point_info(p: &points::Point) -> PointInfo {
    let args = match p.sig {
        Sig::Fn { args, .. } => Some(args.iter().map(|(n, l)| ((*n).to_owned(), *l)).collect()),
        _ => None,
    };
    PointInfo { name: p.name.to_owned(), addr: p.base, args }
}

/// The last path component of a module, without `.rs`.
pub fn leaf(module: &str) -> &str {
    let l = module.trim_end_matches('/').rsplit('/').next().unwrap_or(module);
    l.strip_suffix(".rs").unwrap_or(l)
}

/// The callees a draft may call through their port: the members of cluster
/// `id` and of every `tier = "rust"` cluster, each with its port function's
/// path (`name` inside the cluster's own module, `module::name` outside).
pub fn ported(m: &Model, id: u32, specs: &[ClusterSpec], point_at: &dyn Fn(u32) -> Option<PointInfo>) -> BTreeMap<u32, Option<String>> {
    let by: BTreeMap<u32, &ClusterSpec> = specs.iter().map(|s| (s.id, s)).collect();
    let mut out = BTreeMap::new();
    for (&a, x) in &m.analysis {
        if !m.funcs.contains_key(&a) {
            continue;
        }
        let path_prefix = if x.cluster == id {
            String::new()
        } else if by.get(&x.cluster).is_some_and(|s| s.rust) {
            format!("{}::", leaf(&by[&x.cluster].module))
        } else {
            continue;
        };
        out.insert(a, point_at(a).map(|p| format!("{path_prefix}{}", p.name.to_lowercase())));
    }
    out
}

/// `ports/registration/<cluster>.rs`: one registration per member lifted code
/// enters (`calls_in`). Returns the file's text and the rows for members that
/// cannot be registered.
pub fn registration(m: &Model, id: u32, members: &BTreeSet<u32>, module_leaf: &str, point_at: &dyn Fn(u32) -> Option<PointInfo>) -> (String, Vec<Row>) {
    let entered: BTreeSet<u32> = m
        .edges
        .iter()
        .filter(|e| members.contains(&e.to) && !members.contains(&e.from) && m.funcs.get(&e.from).is_some_and(|f| f.side == Side::Lifted))
        .map(|e| e.to)
        .collect();
    let mut out = format!("// Generated by `h2 port plumb c{id}`. Rerun the tool; do not edit.\n// One registration per member that lifted code enters.\n");
    let mut rows = Vec::new();
    for a in entered {
        match point_at(a) {
            Some(p) => {
                out.push_str(&format!("reg.implement_async(&points::{0}, \"{0}\", |cx| Box::pin({module_leaf}::{1}(cx)));\n", p.name, p.name.to_lowercase()));
            }
            None => rows.push(Row {
                rule: 1,
                file: format!("ports/registration/c{id}.rs"),
                line: 0,
                rewritten: false,
                note: format!("no point at {a:#x}, so lifted callers cannot enter it"),
            }),
        }
    }
    (out, rows)
}

/// Every `.rs` file of a port: the directory `module`, or `module.rs`.
fn port_files(root: &Path, module: &str) -> Result<Vec<PathBuf>> {
    let p = root.join(module);
    let mut out = Vec::new();
    if p.is_dir() {
        let mut stack = vec![p];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d)?.flatten() {
                let q = e.path();
                if q.is_dir() {
                    stack.push(q);
                } else if q.extension().is_some_and(|x| x == "rs") {
                    out.push(q);
                }
            }
        }
    } else if p.with_extension("rs").is_file() {
        out.push(p.with_extension("rs"));
    } else if p.is_file() {
        out.push(p);
    } else {
        bail!("module {module} is neither a directory nor a .rs file");
    }
    out.sort();
    Ok(out)
}

/// What a run found.
pub struct Outcome {
    /// Files whose text changes: path, old text, new text.
    pub changes: Vec<(PathBuf, String, String)>,
    pub rows: Vec<Row>,
}

/// Runs the rules over `files` (path and text).
pub fn plumb_files(root: &Path, files: &[(PathBuf, String)], cx: &Ctx) -> Result<Outcome> {
    let mut changes = Vec::new();
    let mut rows = Vec::new();
    for (path, src) in files {
        let rel = path.strip_prefix(root).unwrap_or(path).display().to_string();
        let (text, r) = rewrite::plumb(&rel, src, cx).map_err(anyhow::Error::msg)?;
        rows.extend(r);
        if &text != src {
            changes.push((path.clone(), src.clone(), text));
        }
    }
    Ok(Outcome { changes, rows })
}

fn report_text(rows: &[Row], check: bool) -> String {
    let mut s = String::new();
    for rule in 1..=3u8 {
        let done = rows.iter().filter(|r| r.rule == rule && r.rewritten).count();
        let left = rows.iter().filter(|r| r.rule == rule && !r.rewritten).count();
        let title = ["calls across the cut", "guest calls", "raw field access"][usize::from(rule) - 1];
        s.push_str(&format!("rule {rule} ({title}): {done} {}, {left} left\n", if check { "pending" } else { "rewritten" }));
        for r in rows.iter().filter(|r| r.rule == rule) {
            s.push_str(&format!("  {}:{}: {}{}\n", r.file, r.line, if r.rewritten { "" } else { "left: " }, r.note));
        }
    }
    s
}

fn report_json(rows: &[Row], pending: bool) -> serde_json::Value {
    json!({
        "pending": pending,
        "rows": rows.iter().map(|r| json!({
            "rule": r.rule, "file": r.file, "line": r.line,
            "status": if r.rewritten { "rewritten" } else { "left" }, "note": r.note,
        })).collect::<Vec<_>>(),
    })
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut it = args.into_iter();
    let Some(cmd) = it.next() else {
        return Err(HELP.error("expected a command"));
    };
    if matches!(cmd.as_str(), "-h" | "--help") {
        HELP.exit();
    }
    if cmd != "plumb" {
        return Err(HELP.error(format!("unknown port command {cmd}")));
    }
    let (mut check, mut json_out, mut db, mut ports, mut pos) = (false, false, None, None, Vec::new());
    while let Some(a) = it.next() {
        match a.as_str() {
            "--check" => check = true,
            "--json" => json_out = true,
            "--db" => db = Some(PathBuf::from(it.next().context("--db needs a file")?)),
            "--ports" => ports = Some(PathBuf::from(it.next().context("--ports needs a directory")?)),
            "-h" | "--help" => HELP.exit(),
            f if f.starts_with("--") => return Err(HELP.unknown(f)),
            _ => pos.push(a),
        }
    }
    let spec = pos.first().ok_or_else(|| HELP.error("plumb needs a cluster id"))?;
    let root = repo_root();
    let ports = ports.unwrap_or_else(|| root.join("ports"));
    let m = Model::load(&db.unwrap_or_else(build::default_db))?;
    let scope = brief::scope(&m, spec)?;
    let Some(id) = scope.cluster else { bail!("{spec} is not a stored cluster (h2 graph clusters)") };

    let clusters_toml = ports.join("clusters.toml");
    let specs = parse_clusters(&std::fs::read_to_string(&clusters_toml).with_context(|| format!("{} (see h2 port plumb in docs/apps/cli/translated-tier.md)", clusters_toml.display()))?)?;
    let me = specs.iter().find(|s| s.id == id).with_context(|| format!("cluster c{id} is not in {}", clusters_toml.display()))?;
    let names = match std::fs::read_to_string(ports.join("names.toml")) {
        Ok(t) => parse_names(&t)?,
        Err(_) => Names::default(),
    };
    let views = layout::load_views(&root.join("crates/hooking/guest-layout/src")).map_err(anyhow::Error::msg)?;

    let point_at = |a: u32| points::by_base(a).map(point_info);
    let point_named = |n: &str| points::ALL.iter().copied().find(|p| p.name == n).map(point_info);
    let ported = ported(&m, id, &specs, &point_at);
    let cx = Ctx { point_at: &point_at, point_named: &point_named, ported: &ported, views: &views, names: &names };

    let mut files = Vec::new();
    for p in port_files(&root, &me.module)? {
        let t = std::fs::read_to_string(&p).with_context(|| p.display().to_string())?;
        files.push((p, t));
    }
    let mut out = plumb_files(&root, &files, &cx)?;

    let (reg_text, reg_rows) = registration(&m, id, &scope.members, leaf(&me.module), &point_at);
    out.rows.extend(reg_rows);
    let reg_path = ports.join("registration").join(format!("c{id}.rs"));
    let reg_old = std::fs::read_to_string(&reg_path).ok();
    let reg_pending = reg_old.as_deref() != Some(reg_text.as_str());
    if reg_pending {
        out.rows.push(Row {
            rule: 1,
            file: reg_path.strip_prefix(&root).unwrap_or(&reg_path).display().to_string(),
            line: 0,
            rewritten: true,
            note: "registration rows written".into(),
        });
    }

    let pending = !out.changes.is_empty() || reg_pending;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report_json(&out.rows, pending))?);
    } else {
        print!("{}", report_text(&out.rows, check));
    }
    if check {
        if pending {
            std::process::exit(1);
        }
        return Ok(());
    }
    for (p, _, new) in &out.changes {
        std::fs::write(p, new).with_context(|| p.display().to_string())?;
    }
    if reg_pending {
        std::fs::create_dir_all(reg_path.parent().unwrap_or(&ports))?;
        std::fs::write(&reg_path, reg_text)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
