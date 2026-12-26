//! Static checks that catch a pruning crash before a boot
//! (docs/recompiler/emit/lift-pruning.md, "Static checks").
//!
//! Three crashes each needed a boot to find: Rust called a guest function
//! that was left out with the replaced root that alone reached it; a port
//! resumed into the left-out body of a replaced entry; the plan named one
//! address twice. The checks run over the feature plan of every boot
//! profile and the keep set the retail image gets from it:
//!
//! | Test | Catches |
//! |---|---|
//! | [`every_profile_plan_resolves_without_conflicts`] | two names at an address, two implementations, an unordered pair: every conflict of every profile, not the first panic |
//! | [`rust_calls_and_resumes_land_in_kept_code`] | a guest target Rust calls or resumes at, found in the source or declared by a feature, that lies in dropped code with no replaced root to blame |
//! | [`callees_of_replaced_bodies_are_not_called_by_rust`] | the same, for dropped code a replaced body alone reaches: the report names the root and the call path from it |
//! | [`required_hooks_of_always_on_features_are_on_kept_code`] | a required hook on left-out code, which refuses the boot |
//!
//! The image-backed checks read `$H2_XBE` (or `disc/default.xbe` in the
//! checkout) and skip without one, as the lifted differential tests do.
//! The scanner and the resolver have tests of their own that need no image.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::profiles::{profile_cases, profile_plans, registry};

// ---------------------------------------------------------------------------
// The source scan.
// ---------------------------------------------------------------------------

/// What a source site does with the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A guest call or `TransferAbi::jump(X)` enters the function at `X`.
    Call,
    /// `TransferAbi::resume(X)` selects a native or generated continuation.
    Resume,
    /// A hook explicitly hands control back to a generated selector.
    GeneratedResume,
    /// An element of a `GUEST_CALLS`-style list.
    List,
}

/// One place Rust names a guest address.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Site {
    /// Relative to `crates/`.
    file: String,
    line: usize,
    kind: Kind,
    /// The argument as written.
    expr: String,
}

/// Every `.rs` file under `dir`, sorted, not following symlinks.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if name != "target" && name != "node_modules" && !name.starts_with('.') {
                walk(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

/// Bodies that call the guest only under the differential tests: their
/// producers are cut and nothing in a running frame calls them
/// (`light_gather` module docs). Their guest names are not Rust calls of the
/// game.
const DIFFERENTIAL_ONLY: &[&str] = &[
    "engine/engine/src/render/light_gather/frame.rs",
    "engine/engine/src/render/light_gather/items.rs",
    "engine/engine/src/render/light_gather/passes.rs",
    "engine/engine/src/render/light_gather/first_person.rs",
    "engine/engine/src/render/light_gather/object_shadows.rs",
    "engine/engine/src/render/light_gather/object_shadows/",
    // The Havok closest-query port is an oracle (`sim_physics::ORACLES`),
    // never installed; its guest calls run under the differential tests.
    "engine/engine/src/sim_physics/support.rs",
    // Only built for the lifted comparison in sim_native_differential.rs.
    "engine/engine/src/sim_native/object.rs",
];

/// Test, bench and example sources, and this file: what runs in a test
/// does not run in the game.
fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    DIFFERENTIAL_ONLY.iter().any(|p| rel == *p || (p.ends_with('/') && rel.starts_with(p)))
        || rel.split('/').any(|c| matches!(c, "tests" | "benches" | "examples"))
        || name == "tests.rs"
        || name.ends_with("_tests.rs")
        || name == "prune_check.rs"
}

/// The file's non-test code with comment lines blanked, line numbers kept:
/// everything before a `#[cfg(test)]` module.
fn live_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::with_capacity(text.len());
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t == "#[cfg(test)]" {
            let next = lines[i + 1..].iter().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
            let is_mod = ["mod ", "pub mod ", "pub(crate) mod ", "pub(super) mod "].iter().any(|p| next.starts_with(p));
            if is_mod {
                break;
            }
        }
        if !t.starts_with("//") {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// The text up to the delimiter that closes the one `s` is inside.
fn balanced(s: &str, open: char, close: char) -> Option<&str> {
    let mut depth = 1usize;
    for (i, ch) in s.char_indices() {
        if i > 4000 {
            return None;
        }
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(&s[..i]);
            }
        }
    }
    None
}

/// `s` split at the commas outside any bracket.
fn split_top(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

fn line_of(text: &str, at: usize) -> usize {
    text.as_bytes()[..at].iter().filter(|&&b| b == b'\n').count() + 1
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The guest addresses a file's live text names, by the shapes Rust uses:
/// `GuestCall::new(X)`, `TransferAbi::resume(X)` / `jump(X)`,
/// `g.call(c, X, ret)` and the elements of a `..CALLS: &[u32]` list.
fn find_sites(file: &str, text: &str) -> Vec<Site> {
    let mut out = Vec::new();
    let mut push = |at: usize, kind: Kind, expr: &str| {
        out.push(Site { file: file.to_owned(), line: line_of(text, at), kind, expr: expr.trim().to_owned() });
    };
    for (pat, kind) in [
        ("GuestCall::new(", Kind::Call),
        ("TransferAbi::resume(", Kind::Resume),
        ("TransferAbi::jump(", Kind::Call),
    ] {
        for (at, _) in text.match_indices(pat) {
            if let Some(args) = balanced(&text[at + pat.len()..], '(', ')') {
                push(at, kind, args);
            }
        }
    }
    // `SoundCall::new(entry, then)`: a HaloScript builtin body hands the
    // driver a guest call (`engine::hs_runtime::sound::run`); the evaluator
    // that made it is replaced, so its callee must be declared.
    for (at, _) in text.match_indices("SoundCall::new(") {
        let Some(args) = balanced(&text[at + "SoundCall::new(".len()..], '(', ')') else { continue };
        if let Some(entry) = split_top(args).first() {
            push(at, Kind::Call, entry);
        }
    }
    // `g.call(c, target, return_site)`: the first argument is the context,
    // the second the guest callee. The return site is a Rust segment
    // boundary (the caller continues the body through a runner
    // continuation), not guest code. A call of another shape (fewer than
    // three arguments, a path first) is not this one.
    for (at, _) in text.match_indices(".call(") {
        let Some(args) = balanced(&text[at + ".call(".len()..], '(', ')') else { continue };
        let parts = split_top(args);
        if parts.len() < 3 || !is_ident(parts[0]) {
            continue;
        }
        push(at, Kind::Call, parts[1]);
    }
    for (at, _) in text.match_indices("CALLS: &[u32]") {
        let rest = &text[at..];
        // The list is the first `&[` after the `=`, not the type's.
        let Some(eq) = rest.find('=').filter(|&eq| eq < 40) else { continue };
        let Some(list) = rest[eq..].find("&[").map(|i| eq + i + 2) else { continue };
        if let Some(body) = balanced(&rest[list..], '[', ']') {
            for element in split_top(body) {
                push(at + list, Kind::List, element);
            }
        }
    }
    out
}

/// One identifier-or-literal of an address expression: its path, and
/// whether `.base` followed it (a `Point`).
type Token = (String, bool);

/// The address-shaped tokens of `expr`: hex literals and `UPPER_CASE`
/// paths, with `.base` noted. A local variable or a field read yields none.
fn tokens(expr: &str) -> Vec<Token> {
    let mut out = Vec::new();
    for part in expr.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':' || c == '.')) {
        let part = part.trim_matches('.');
        let (path, base) = match part.strip_suffix(".base") {
            Some(p) => (p, true),
            None => (part, false),
        };
        if path.is_empty() || path.contains('.') {
            continue;
        }
        let last = path.rsplit("::").next().unwrap_or(path);
        let literal = last.starts_with("0x");
        let upper = last.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && last.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if literal || upper {
            out.push((path.to_owned(), base));
        }
    }
    out
}

/// `0x000b_8d30` (with an optional `u32` suffix) as a number.
fn literal(tok: &str) -> Option<u32> {
    let hex = tok.strip_prefix("0x")?;
    let digits: String = hex.chars().take_while(|c| c.is_ascii_hexdigit() || *c == '_').filter(|c| *c != '_').collect();
    u32::from_str_radix(&digits, 16).ok()
}

/// What the source says an `UPPER_CASE` name is: the points table and every
/// `const NAME: u32 = ...;` of the tree.
#[derive(Default)]
struct Names {
    /// `NAME @ 0xADDR` rows of the points tables.
    points: BTreeMap<String, u32>,
    /// Name to the (file, right-hand side) of each definition.
    consts: BTreeMap<String, Vec<(String, String)>>,
}

impl Names {
    fn add_file(&mut self, file: &str, text: &str) {
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim();
            if t.starts_with("//") {
                continue;
            }
            // A points row: `NAME @ 0x0013_7fe0: [...]`.
            if let Some((name, rest)) = t.split_once(" @ 0x") {
                if is_ident(name) && name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                    if let Some(v) = literal(&format!("0x{rest}")) {
                        self.points.insert(name.to_owned(), v);
                    }
                }
                continue;
            }
            // `const NAME: u32 = rhs;`, the right-hand side on this line or
            // the next two.
            let Some(at) = t.find("const ") else { continue };
            let after = &t[at + "const ".len()..];
            let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let Some(rest) = after[name.len()..].strip_prefix(": u32") else { continue };
            let mut rhs = rest.trim_start().strip_prefix('=').unwrap_or("").to_owned();
            for extra in lines.iter().skip(i + 1).take(2) {
                if rhs.contains(';') {
                    break;
                }
                rhs.push(' ');
                rhs.push_str(extra.trim());
            }
            let Some(end) = rhs.find(';') else { continue };
            self.consts.entry(name).or_default().push((file.to_owned(), rhs[..end].trim().to_owned()));
        }
    }

    /// The addresses a token can mean, from `file`. A name defined in more
    /// than one other file with different values is ambiguous and gives none.
    fn token(&self, tok: &Token, file: &str, depth: u8) -> BTreeSet<u32> {
        let (path, base) = tok;
        if let Some(v) = literal(path) {
            return BTreeSet::from([v]);
        }
        let name = path.rsplit("::").next().unwrap_or(path);
        if !base {
            if let Some(defs) = self.consts.get(name) {
                let own: Vec<_> = defs.iter().filter(|(f, _)| f == file).collect();
                let from_own = !own.is_empty();
                let chosen: Vec<_> = if from_own { own } else { defs.iter().collect() };
                let mut out = BTreeSet::new();
                for (f, rhs) in chosen {
                    let toks = tokens(rhs);
                    if depth < 4 && toks.len() == 1 {
                        out.extend(self.token(&toks[0], f, depth + 1));
                    }
                }
                if from_own || out.len() <= 1 {
                    return out;
                }
                return BTreeSet::new();
            }
        }
        self.points.get(name).map(|&v| BTreeSet::from([v])).unwrap_or_default()
    }

    fn expr(&self, expr: &str, file: &str) -> BTreeSet<u32> {
        tokens(expr).iter().flat_map(|t| self.token(t, file, 0)).collect()
    }
}

/// The scan of the tree: every site, and the names to read them with.
struct Scan {
    sites: Vec<Site>,
    names: Names,
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scan() -> &'static Scan {
    static SCAN: OnceLock<Scan> = OnceLock::new();
    SCAN.get_or_init(|| {
        let root = crates_dir();
        let mut files = Vec::new();
        walk(&root, &mut files);
        let mut names = Names::default();
        let mut sites = Vec::new();
        for path in files {
            let rel = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if rel.starts_with("hooking/guest-layout/") || !is_test_file(&rel) {
                names.add_file(&rel, &text);
            }
            if is_test_file(&rel) {
                continue;
            }
            sites.extend(find_sites(&rel, &live_text(&text)));
        }
        Scan { sites, names }
    })
}

// ---------------------------------------------------------------------------
// The image and its keep set.
// ---------------------------------------------------------------------------

/// The retail image, its call graph and the keep set the profiles' plans
/// give it, built once per test binary.
struct Ctx {
    x: &'static xbe::Xbe<'static>,
    replaced: emit::pruned::Replaced,
    keep: analyze::prune::Keep,
    graph: analyze::prune::Graph,
}

/// A guest address Rust names, and where.
#[derive(Clone, Debug)]
struct Target {
    addr: u32,
    kind: Kind,
    /// `file:line` of the site, or the feature that declared it.
    at: String,
}

/// A target in code the lift left out.
#[derive(Debug)]
struct Finding {
    target: Target,
    /// The function the target lies in.
    owner: u32,
    /// The replaced entries whose bodies reach it; empty when none does.
    roots: BTreeSet<u32>,
}

/// `$H2_XBE`, or `disc/default.xbe` in the checkout, parsed and analysed
/// once. `None` (with a note) without an image; a named file that is not
/// there panics.
fn ctx() -> Option<&'static Ctx> {
    static CTX: OnceLock<Option<Ctx>> = OnceLock::new();
    CTX.get_or_init(|| {
        let path = match std::env::var_os("H2_XBE") {
            Some(p) => {
                let p = PathBuf::from(p);
                assert!(p.is_file(), "H2_XBE={}: no such file", p.display());
                p
            }
            None => {
                let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/default.xbe");
                if !p.is_file() {
                    eprintln!("prune_check: no retail image ($H2_XBE or disc/default.xbe); skipping");
                    return None;
                }
                p
            }
        };
        let data: &'static [u8] = Box::leak(std::fs::read(&path).unwrap().into_boxed_slice());
        let x: &'static xbe::Xbe<'static> = Box::leak(Box::new(xbe::Xbe::parse(data).unwrap()));
        // Use the same entry boundaries as the desktop emitter. In particular,
        // a pinned interior gate should not keep its replaced caller alive.
        crate::register_image_entries();
        let (analysis, _) = recomp::analyze_cached(x, recomp::analysis_cache(data).as_deref()).unwrap();
        // What `recomp::prune::plan` does with the registered list.
        let mut replaced = super::lift_replaced();
        replaced.entries.retain(|addr, _| analysis.functions.contains_key(addr));
        replaced.declared.retain(|addr, _| analysis.functions.contains_key(addr));
        let keep = replaced.keep(x, &analysis);
        let graph = analyze::prune::Graph::build(x, &analysis);
        Some(Ctx { x, replaced, keep, graph })
    })
    .as_ref()
}

impl Ctx {
    fn in_code(&self, va: u32) -> bool {
        self.x
            .sections
            .iter()
            .any(|s| analyze::is_code_section(s) && va >= s.va && va < s.va.wrapping_add(s.vsize))
    }

    /// The function an address is in: its entry, a CFG interior entry, or
    /// the function before it.
    fn owner(&self, va: u32) -> Option<u32> {
        if !self.in_code(va) {
            return None;
        }
        self.graph
            .interior
            .get(&va)
            .copied()
            .or_else(|| self.graph.functions.contains_key(&va).then_some(va))
            .or_else(|| self.graph.functions.range(..=va).next_back().map(|(&f, _)| f))
    }

    /// The replaced entries the lift left out.
    fn omitted_roots(&self) -> Vec<emit::pruned::Root> {
        self.replaced.entries.values()
            .chain(self.replaced.declared.values())
            .filter(|root| self.keep.dropped.contains_key(&root.entry))
            .cloned()
            .collect()
    }

    /// Install only omitted roots, as the emitted table does. With no image
    /// handlers loaded, every claimed resume belongs to a native callback.
    fn findings(&self, targets: &[Target]) -> Vec<Finding> {
        let mut dispatch = runtime::Dispatch::default();
        let roots = self.omitted_roots();
        crate::install_table_callbacks(&mut dispatch, self.x, &roots).unwrap();
        let mut out = Vec::new();
        for t in targets {
            let answered = match t.kind {
                Kind::Call | Kind::List => self.replaced.entries.contains_key(&t.addr),
                Kind::Resume => dispatch.resume_claimed(t.addr),
                Kind::GeneratedResume => false,
            };
            if answered {
                continue;
            }
            let Some(owner) = self.owner(t.addr) else { continue };
            let Some(dropped) = self.keep.dropped.get(&owner) else { continue };
            out.push(Finding { target: t.clone(), owner, roots: dropped.by.clone() });
        }
        out
    }

    /// The shortest chain of dropped functions from the replaced `root` to
    /// `to`, as entries.
    fn path(&self, root: u32, to: u32) -> Vec<u32> {
        let mut prev: BTreeMap<u32, u32> = BTreeMap::new();
        let mut seen = BTreeSet::from([root]);
        let mut queue = VecDeque::from([root]);
        while let Some(f) = queue.pop_front() {
            if f == to {
                break;
            }
            let Some(node) = self.graph.functions.get(&f) else { continue };
            for &t in node.targets.iter().chain(&node.refs) {
                let Some(o) = self.owner(t) else { continue };
                if self.keep.dropped.contains_key(&o) && seen.insert(o) {
                    prev.insert(o, f);
                    queue.push_back(o);
                }
            }
        }
        let mut out = vec![to];
        let mut cur = to;
        while let Some(&p) = prev.get(&cur) {
            out.push(p);
            cur = p;
        }
        out.reverse();
        out
    }

    fn root_name(&self, root: u32) -> String {
        match self.replaced.entries.get(&root) {
            Some(r) => format!("{} ({root:#010x})", r.point),
            None => format!("{root:#010x}"),
        }
    }

    fn describe(&self, f: &Finding) -> String {
        let t = &f.target;
        let kind = match t.kind {
            Kind::Call => "calls",
            Kind::Resume | Kind::GeneratedResume => "resumes at",
            Kind::List => "lists",
        };
        let mut s = format!("{}: {kind} {:#010x}, in {:#010x}, left out of the lift", t.at, t.addr, f.owner);
        if let Some(&root) = f.roots.iter().next() {
            let chain: Vec<String> = self.path(root, f.owner).iter().map(|a| format!("{a:#x}")).collect();
            let others = f.roots.len() - 1;
            s.push_str(&format!(
                "; cut with {}{}, reached through {}",
                self.root_name(root),
                if others > 0 { format!(" and {others} more") } else { String::new() },
                chain.join(" -> ")
            ));
        }
        s
    }
}

pub(super) const SOUND_OWNER_SLOTS: [(u32, u32); 13] = [
    (0x44a110, 0x21bf00),
    (0x44a114, 0x21ac30),
    (0x44a11c, 0x21acc0),
    (0x44a120, 0x21adb0),
    (0x44a130, 0x21bfb0),
    (0x44a148, 0x21c140),
    (0x44a1c0, 0x21d9f0),
    (0x44a1c4, 0x21da30),
    (0x44a1c8, 0x21da50),
    (0x44a1cc, 0x21da70),
    (0x44a1d0, 0x21da90),
    (0x44a1d4, 0x21db30),
    (0x44a1e0, 0x21d970),
];

#[test]
fn the_audio_cut_keeps_the_container_and_voice_callbacks() {
    let Some(c) = ctx() else { return };
    for (entry, _, _) in dsound::xwma::ENTRIES {
        assert_eq!(c.replaced.entries[&entry].feature, "host:dsound");
        assert!(c.keep.dropped.contains_key(&entry), "codec entry {entry:#x}");
    }
    for k in engine::voice_transform::KERNELS {
        assert_eq!(c.replaced.entries[&k.entry].feature, "host:dsound");
        assert!(c.keep.dropped.contains_key(&k.entry), "still lifted {}", k.name);
    }
    for entry in [
        dsound::register::COMPLETION_DPC_TARGET,
        0x0037_f38a, 0x0037_f3a8, // XPP calls the native packet overrides
        0x0033_21c5, 0x0033_21cd, // DirectSound destructor adjustments
        0x0037_ad25, // CDirectSoundStream::Process
        0x0033_21d5, 0x0033_2368, // the decoder's two .text helpers
        0x0038_c0d5, 0x0038_caf0, 0x0039_1ca6, // codec implementation
    ] {
        assert!(c.keep.dropped.contains_key(&entry), "still lifted {entry:#x}");
    }
    for entry in [
        0x0038_7e31, 0x0038_7503, 0x0038_7e3a, // XWMAXMO, Process, reader
        0x0038_8533, 0x0038_86b0, 0x0038_8777, 0x0039_01a2, // step, PCM, input, shared helper
        0x0033_3055, 0x0033_2f4c, 0x0033_4322, // XHV create, original DPC, talker
        0x0033_6d98, 0x0033_77e0, 0x0033_6ae5, 0x0033_70ca, // encode, core, dequeue, mail
        0x0041_1143, 0x0041_0e77, 0x0041_12dc, // optional local communicator
        0x0035_5708, 0x0035_59f8, 0x0036_7d6e, // codec drivers and the reachable voice path
    ] {
        assert!(c.keep.kept.contains(&entry), "missing guest audio code {entry:#x}");
    }
    // Each voice completion hands the packet to its talker. Both ends of
    // each route must have an exact native entry after pruning.
    for (completion, talker) in [(0x3351a9, 0x334ca5), (0x3351c0, 0x334d1f)] {
        assert!(c.graph.functions[&completion].targets.contains(&talker));
        for (entry, feature) in [
            (completion, crate::voice_chat_methods::FEATURE),
            (talker, crate::voice_participant_methods::FEATURE),
        ] {
            assert_eq!(c.replaced.entries[&entry].feature, feature);
            assert!(c.keep.dropped.contains_key(&entry), "still lifted {entry:#x}");
        }
    }
    // Each slot belongs to an owner constructed by a replaced loop or
    // effect start. The adjacent generic callback at 0x44a128 is shared.
    let slots = SOUND_OWNER_SLOTS;
    let owner_table = |p| (0x44a110..0x44a150).contains(&p) || (0x44a1c0..0x44a200).contains(&p);
    // The slot also belongs to non-sound users. Its shared implementation
    // returns true and pops two words, independently of the sound table.
    let shared = 0xa5750;
    assert_eq!(c.graph.stored_at.get(&0x44a128), Some(&shared));
    assert!(c.graph.stored_at.iter().any(|(&at, &entry)| entry == shared && !owner_table(at)));
    assert_eq!(c.replaced.entries[&shared].feature, crate::scalar_returns::FEATURE);
    assert!(c.keep.dropped.contains_key(&shared));
    for (slot, entry) in slots {
        assert_eq!(c.graph.stored_at.get(&slot), Some(&entry));
        assert_eq!(c.replaced.entries[&entry].feature, "sim-sound-table");
        assert!(c.keep.dropped.contains_key(&entry), "live slot {slot:#x}");
        assert!(!c.replaced.calls.contains(&entry));
        assert!(!c.graph.stored_at.iter().any(|(&at, &v)| v == entry && slot != at));
    }
    for (&addr, node) in &c.graph.functions {
        if node.data_addrs.iter().any(|&p| owner_table(p)) {
            assert!(!c.keep.kept.contains(&addr), "live owner table reader {addr:#x}");
        }
        if c.keep.kept.contains(&addr) {
            for target in node.targets.iter().chain(&node.refs) {
                let owner = c.graph.interior.get(target).unwrap_or(target);
                assert!(!slots.iter().any(|(_, e)| e == owner), "live owner call {addr:#x} -> {target:#x}");
            }
        }
    }
    assert!(!c.graph.data_pointers.iter().any(|&(_, p)| owner_table(p)));
    let audit = c.replaced.gap_audit.as_ref().unwrap();
    assert_eq!(emit::fnv64(c.x.data()), audit.image);
    // Include unaligned words and executable sections, beyond the graph's
    // stored-pointer scan. Relative transfers are checked by the CFG below.
    let audited: BTreeSet<_> = audit.entries.iter().copied().collect();
    assert_eq!(audited.len(), audit.entries.len());
    for word in c.x.data().windows(4) {
        let value = u32::from_le_bytes(word.try_into().unwrap());
        assert!(!audited.contains(&value), "image holds {value:#x}");
    }
    for &entry in audit.entries {
        assert_eq!(c.graph.functions[&entry].source, analyze::Source::GapScan);
        assert!(c.keep.dropped[&entry].by.is_empty(), "unexpected cut root {entry:#x}");
        assert!(!c.graph.stored.contains(&entry));
        assert!(!c.graph.functions.values().any(|n| n.refs.contains(&entry) || n.targets.contains(&entry)));
    }
    // The alternate audio kernels have no fall-through from the previous
    // routine. Peel only the alignment instructions at those boundaries.
    let (_, variants, alignment) = super::profiles::gap_groups(audit.entries);
    for &target in c.replaced.calls.iter().chain(c.graph.stored_at.values()) {
        if let Some(owner) = c.owner(target) {
            assert!(!variants.contains(&owner), "callback or resume at {target:#x}");
        }
    }
    for &caller in &c.keep.kept {
        let node = &c.graph.functions[&caller];
        for target in node.targets.iter().chain(&node.refs) {
            let owner = c.graph.interior.get(target).unwrap_or(target);
            assert!(!variants.contains(owner), "live reference {caller:#x} -> {target:#x}");
        }
    }
    for &entry in variants {
        let mut tail = c.x.bytes_at(entry - 20, 20).unwrap();
        loop {
            let padding = match tail {
                [.., 0x8d, 0xa4, 0x24, 0, 0, 0, 0] => 7,
                [.., 0x8d, 0x9b, 0, 0, 0, 0] => 6,
                [.., 0x8d, 0x64, 0x24, 0] | [.., 0x8d, 0x74, 0x26, 0] => 4,
                [.., 0x8d, 0x49 | 0x76, 0] => 3,
                [.., 0x90 | 0xcc] => 1,
                [.., 0xc3] | [.., 0xc2, 12, 0] => break,
                [.., 0xeb, n] if (*n as i8) < 0 => break,
                [.., 0xe9, _, _, _, 0xff] => break,
                [.., 0xe9, _, _, _, 0xff, 0, 0, 0, 0, 0, 0, 0, 0] => break,
                _ => panic!("missing audio boundary before {entry:#x}"),
            };
            tail = &tail[..tail.len() - padding];
        }
    }
    assert_eq!(c.x.read_u32(0x453f4c).unwrap(), 0x366465);
    assert!(c.keep.kept.contains(&0x366465), "shared dot product tail");
    // Check the instruction before every padding run. A hot-patchable
    // function can also start with MOV EDI,EDI, so the bytes alone do
    // not distinguish these from valid entries.
    for &entry in alignment {
        let bytes = c.x.bytes_at(entry - 12, 24).unwrap();
        let (before, at) = bytes.split_at(12);
        let fill = match at {
            [0x8b, 0xff, ..] => 2, // mov edi,edi
            [0x8b, 0xf6, 0x8d, 0xbc, 0x27, 0, 0, 0, 0, ..] => 9,
            [0x8b, 0xf6, ..] => 2, // mov esi,esi
            [0xeb, 3, 0x8d, 0x49, 0, ..] => 5,
            [5, 0, 0, 0, 0, 0x90, 0x90, 0x90, ..] => 8,
            [5, 0, 0, 0, 0, ..] => 5,
            _ => panic!("unexpected alignment bytes at {entry:#x}"),
        };
        let prefix = [0x8d, 0xa4, 0x24, 0, 0, 0, 0]; // lea esp,[esp]
        let jump = before.strip_suffix(&prefix).unwrap_or(before);
        let skip = before.len() - jump.len() + fill;
        match jump {
            [.., 0xc3] => {
                let next = entry + fill as u32;
                assert!(c.keep.kept.contains(&next), "lost aligned entry {next:#x}");
            }
            [.., 0xeb, n] => assert!((*n as i8 as i32) >= skip as i32, "short jump at {entry:#x}"),
            [.., 0xe9, a, b, d, e] => {
                let n = i32::from_le_bytes([*a, *b, *d, *e]);
                assert!(n >= skip as i32, "near jump at {entry:#x}");
            }
            _ => panic!("no branch over {entry:#x}"),
        }
    }
    // Nine FFT targets skip alignment instructions. An instruction address
    // alone does not give the dispatcher a way into the lifted function.
    let mut interior = BTreeSet::new();
    for slot in (0x0046_5218..0x0046_52d8).step_by(4) {
        let target = c.x.read_u32(slot).unwrap();
        if c.keep.kept.contains(&target) {
            continue;
        }
        assert!(c.graph.jump_targets.contains(&target), "no entry for table {slot:#x} -> {target:#x}");
        let owner = c.graph.interior[&target];
        assert!(c.keep.kept.contains(&owner), "table {slot:#x} -> {target:#x} lost {owner:#x}");
        interior.insert(target);
    }
    assert_eq!(
        interior,
        BTreeSet::from([
            0x352d48, 0x352e08, 0x353c28, 0x353d38, 0x353fc8, 0x3540b8, 0x354c28, 0x354e28, 0x354f28,
        ])
    );
}

#[test]
fn the_stream_and_widget_initializers_own_only_private_callbacks() {
    use engine::sim_anim::{CODECS, rotation_op, scale_op, translation_op};
    use sim_objects::object_storage::{STATE_ARRAYS, STATE_STRIDE, STATE_TABLE};

    let Some(c) = ctx() else { return };
    let mut slots = BTreeMap::new();
    for (row, array) in STATE_ARRAYS.iter().enumerate() {
        slots.insert(STATE_TABLE + row as u32 * STATE_STRIDE, array.entry);
    }

    // The stream consumes two triples per codec. The manager independently
    // calls +4. Even an alias of a retired entry in that column is unsafe.
    let mut translations = BTreeSet::new();
    for row in 1..=8 {
        let base = CODECS + 40 * row;
        translations.insert(c.x.read_u32(base + 4).unwrap());
        for offset in [0, 8, 12, 16, 20] {
            let slot = base + offset;
            let entry = c.x.read_u32(slot).unwrap();
            let owned = match offset {
                0 | 12 => rotation_op(entry).is_some(),
                8 | 20 => scale_op(entry).is_some(),
                _ => translation_op(entry).is_some(),
            };
            assert!(owned, "unrecognized channel at {slot:#x}");
            if matches!(entry, 0x28c470 | 0x28c530 | 0x28c790 | 0x28c960 | 0x28cb70 | 0x2c4d60 | 0x2c4de0) {
                slots.insert(slot, entry);
            }
        }
    }
    assert_eq!(translations, BTreeSet::from([0x28c4e0, 0x2c4da0, 0x28c750, 0x28cf40, 0x28d6f0]));
    let entries: BTreeSet<_> = slots.values().copied().collect();
    assert_eq!((slots.len(), entries.len()), (16, 10));
    for entry in translations {
        assert!(!entries.contains(&entry));
        assert!(c.keep.kept.contains(&entry) || c.replaced.entries.contains_key(&entry));
    }
    for &entry in &entries {
        assert_eq!(c.replaced.entries[&entry].feature, "sim-native");
        assert!(!c.replaced.calls.contains(&entry));
    }
    assert_eq!(entries.iter().map(|pc| c.keep.dropped[pc].bytes).sum::<u32>(), 1208);
    let stored: BTreeMap<_, _> = c.graph.stored_at.iter()
        .filter_map(|(&p, &v)| entries.contains(&v).then_some((p, v)))
        .collect();
    assert_eq!(stored, slots);

    // The stream alone copied the addresses from the table to the
    // transient channel pointers. One evaluator can still be retained by
    // a D3D register value equal to an interior address (not a transfer).
    let dispatch = |&p: &u32| {
        slots.contains_key(&p) || (CODECS - 16..CODECS + 8 * 40 + 24).contains(&p)
    };
    assert!(!c.graph.data_words.values().any(dispatch));
    for &pc in &c.keep.kept {
        let node = &c.graph.functions[&pc];
        assert!(!node.data_addrs.iter().any(dispatch), "live table reader {pc:#x}");
        if node.data_addrs.iter().any(|p| (0x504484..=0x50448c).contains(p)) {
            assert_eq!(pc, 0x28c090, "unexpected channel pointer reader");
        }
        for target in node.targets.iter().chain(&node.refs) {
            let owner = c.graph.interior.get(target).unwrap_or(target);
            assert!(!entries.contains(owner), "live callback {pc:#x} -> {target:#x}");
            if *owner == 0x28c090 {
                assert_eq!((pc, *target), (0x40203c, 0x28c3ff));
                assert!(!node.targets.contains(target));
                // mov dword ptr [ebx+0x7f4], 0x28c3ff
                assert_eq!(c.x.bytes_at(0x402086, 10).unwrap(), [0xc7, 0x83, 0xf4, 7, 0, 0, 0xff, 0xc3, 0x28, 0]);
            }
        }
    }
    for target in scanned_targets() {
        assert!(!c.owner(target.addr).is_some_and(|owner| entries.contains(&owner)), "Rust call {target:?}");
    }
}

#[test]
fn the_lifecycle_driver_bodies_are_dropped_from_the_shared_image() {
    let Some(c) = ctx() else { return };
    use guest_layout::points;
    for point in [
        &points::GAME_NEW_MAP,
        &points::GAME_DISPOSE_MAP,
        &points::STRUCTURE_BSP_ACTIVATE,
        &points::STRUCTURE_BSP_DEACTIVATE,
    ] {
        assert!(
            c.replaced.entries.contains_key(&point.base) && c.keep.dropped.contains_key(&point.base),
            "{} ({:#010x}) is still in the lift: {}",
            point.name,
            point.base,
            analyze::prune::why(&c.graph, &c.keep, point.base),
        );
    }
}

#[test]
fn the_native_lifecycle_callbacks_have_no_other_dispatch_route() {
    use engine::lifecycle::{self, Column, ROW_BYTES, Slot, TABLE, TABLE_BASE};

    let Some(c) = ctx() else { return };
    let mut entries = BTreeSet::new();
    let end = TABLE_BASE + TABLE.len() as u32 * ROW_BYTES;
    for (column, driver) in [
        (Column::NewMap, lifecycle::NEW_MAP),
        (Column::DisposeMap, lifecycle::DISPOSE_MAP),
        (Column::ActivateBsp, lifecycle::ACTIVATE_BSP),
        (Column::DeactivateBsp, lifecycle::DEACTIVATE_BSP),
    ] {
        let Slot::Native { entry, .. } = TABLE[27].slot(column) else { panic!("objects {column:?}") };
        let start = TABLE_BASE + 4 * column.word();
        let slot = start + 27 * ROW_BYTES;
        assert_eq!(c.x.read_u32(slot).unwrap(), entry);
        assert!(entries.insert(entry));
        assert!(c.keep.dropped.contains_key(&driver));
        assert!(c.keep.dropped.contains_key(&entry));
        assert_eq!(c.replaced.entries[&entry].feature, c.replaced.entries[&driver].feature);
        assert!(!c.replaced.calls.contains(&entry));
        let words: Vec<_> = c.graph.stored_at.iter().filter_map(|(&p, &v)| (v == entry).then_some(p)).collect();
        assert_eq!(words, [slot], "shared object callback {entry:#x}");

        // Both directions use the same stride. Check the first and last
        // anchors and every slot between them, including the null words.
        let in_column = |&p: &u32| (start..end).contains(&p) && (p - start) % ROW_BYTES == 0;
        let readers: Vec<_> = c.graph.functions.iter()
            .filter_map(|(&pc, node)| node.data_addrs.iter().any(in_column).then_some(pc))
            .collect();
        assert_eq!(readers, [driver], "unexpected reader of {column:?}");
        assert!(!c.graph.data_words.values().any(in_column));
    }

    // An entry declared replaced without a hook cannot answer a direct
    // caller. Check both the CFG and the source scan before accepting it.
    for &pc in &c.keep.kept {
        let node = &c.graph.functions[&pc];
        for target in node.targets.iter().chain(&node.refs) {
            let owner = c.graph.interior.get(target).unwrap_or(target);
            assert!(!entries.contains(owner), "live call {pc:#x} -> {target:#x}");
        }
    }
    for target in scanned_targets() {
        assert!(!c.owner(target.addr).is_some_and(|owner| entries.contains(&owner)), "Rust call {target:?}");
    }
    for &call in lifecycle::guest_call_slice().iter().chain(sim_objects::table::lifecycle::GUEST_CALLS) {
        assert!(c.replaced.calls.contains(&call), "undeclared guest call {call:#x}");
        let retained_label = c.graph.jump_targets.contains(&call)
            && c.graph.interior.get(&call).is_some_and(|owner| c.keep.kept.contains(owner));
        assert!(
            c.keep.kept.contains(&call) || c.replaced.entries.contains_key(&call) || retained_label,
            "lost call {call:#x}"
        );
    }
}

#[test]
fn the_object_getter_bodies_are_dropped_from_the_shared_image() {
    let Some(c) = ctx() else { return };
    use guest_layout::points;
    for point in [
        &points::OBJECT_NODE_MATRIX,
        &points::OBJECT_HAS_ANIMATION,
        &points::OBJECT_ATTACHED,
        &points::NODE_MASK_EMPTY,
        &points::NODE_MASK_INVERT,
        &points::NODE_MASK_TRIM,
        &points::NODE_MASK_SET,
        &points::ANIMATION_VALID,
        &points::OBJECT_GET_TYPED,
    ] {
        assert!(
            c.replaced.entries.contains_key(&point.base) && c.keep.dropped.contains_key(&point.base),
            "{} ({:#010x}) is still in the lift: {}",
            point.name,
            point.base,
            analyze::prune::why(&c.graph, &c.keep, point.base),
        );
    }
}

/// The present `0x13f10` (replaced in every profile) and the disc-error
/// picture blit `0x13d80` it alone calls are both left out of the image.
/// Needs the graph to ignore `analyze::prune::NOT_CODE_REFS` (the AI
/// routine's `[ecx+0x140bc]` at `0x2724f4`), the one hold that kept the
/// present.
#[test]
fn the_present_and_its_blit_are_dropped_from_the_shared_image() {
    let Some(c) = ctx() else { return };
    use guest_layout::points;
    for point in [&points::RENDER_PRESENT, &points::RENDER_PRESENT_BLIT] {
        assert!(
            c.replaced.entries.contains_key(&point.base) && c.keep.dropped.contains_key(&point.base),
            "{} ({:#010x}) is still in the lift: {}",
            point.name,
            point.base,
            analyze::prune::why(&c.graph, &c.keep, point.base),
        );
    }
}

/// What the plans declare Rust calls or resumes at: `calls_guest` points
/// and each hook's handoffs to generated continuations.
fn declared_targets(plans: &[hooks::Plan]) -> Vec<Target> {
    let mut out = Vec::new();
    for plan in plans {
        for (&addr, point) in &plan.calls_guest {
            out.push(Target { addr, kind: Kind::Call, at: format!("declared call {}", point.name) });
        }
        for chain in plan.chains.values() {
            for hook in chain.hooks() {
                // The implementation installs its own native resumes. Entry
                // ownership and uniqueness are checked per profile in tests.rs.
                let (_, generated) = hook.continuation_sites();
                for &addr in generated {
                    out.push(Target {
                        addr,
                        kind: Kind::GeneratedResume,
                        at: format!("{} resume site of {}", hook.feature, chain.point.name),
                    });
                }
            }
        }
    }
    out.sort_by_key(|t| (t.addr, t.at.clone()));
    out.dedup_by(|a, b| a.addr == b.addr && a.at == b.at);
    out
}

/// What the source names, resolved. The sites no name or literal resolves
/// are counted, not failed: a variable's value is not static.
fn scanned_targets() -> Vec<Target> {
    let scan = scan();
    let mut out = Vec::new();
    let mut unresolved = 0usize;
    for site in &scan.sites {
        let addrs = scan.names.expr(&site.expr, &site.file);
        if addrs.is_empty() {
            unresolved += 1;
        }
        for addr in addrs {
            out.push(Target { addr, kind: site.kind, at: format!("crates/{}:{}", site.file, site.line) });
        }
    }
    eprintln!("prune_check: {} sites in the source, {unresolved} with no static address", scan.sites.len());
    out
}

fn all_targets() -> Vec<Target> {
    let mut targets = declared_targets(&profile_plans());
    targets.extend(scanned_targets());
    targets
}

const FIX: &str = "declare the callee (Builder::calls_guest_at, or a GUEST_CALLS list passed to calls_guest_slice) \
                   or port it, and for a resume site port the continuation or declare it with `resumes`";

// ---------------------------------------------------------------------------
// The checks.
// ---------------------------------------------------------------------------

/// Every profile's plan resolves: no two names at an address, no two
/// implementations of a point, no unordered pair. The boot panics at the
/// first profile that refuses; this lists every conflict of every profile
/// (the render profiles too).
#[test]
fn every_profile_plan_resolves_without_conflicts() {
    use film::RenderHooks::{Desktop, Gpu, Slim};
    let mut refused = Vec::new();
    for (name, case) in profile_cases() {
        if let Err(conflicts) = registry(&case).build(&hooks::Base) {
            refused.extend(conflicts.iter().map(|c| format!("{name}: {c}")));
        }
        for (label, render) in [("Slim", Slim), ("Desktop", Desktop), ("Gpu", Gpu)] {
            if !super::compiled_render_hooks().supports(render) {
                continue;
            }
            if let Err(conflicts) = super::profiles::registry_for_profile(&case, render).build(&hooks::Base) {
                refused.extend(conflicts.iter().map(|c| format!("{name} with {label} render hooks: {c}")));
            }
        }
    }
    refused.sort();
    refused.dedup();
    assert!(refused.is_empty(), "the boot plan refuses:\n{}", refused.join("\n"));
}

/// Every guest address Rust calls or resumes at (the plans' declarations
/// and the source scan: `GuestCall::new`, `g.call`, `TransferAbi::resume`,
/// `GUEST_CALLS` lists) is kept in the lift, unless it is an installed hook
/// entry. A target in dropped code that no replaced root reaches (a cut
/// library, code nothing reaches) is reported here; one a replaced body
/// reaches is [`callees_of_replaced_bodies_are_not_called_by_rust`]'s.
#[test]
fn rust_calls_and_resumes_land_in_kept_code() {
    let Some(c) = ctx() else { return };
    let mut found: Vec<String> = c
        .findings(&all_targets())
        .iter()
        .filter(|f| f.roots.is_empty())
        .map(|f| c.describe(f))
        .collect();
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "Rust names guest code the lift left out; {FIX}:\n{}", found.join("\n"));
}

/// The callees of replaced bodies that only replaced bodies reach are not
/// called by Rust: each such callee is either ported (an installed hook
/// entry) or not named by any Rust entry. The report names the replaced
/// root and the call path from it, so the fix is one declaration.
#[test]
fn callees_of_replaced_bodies_are_not_called_by_rust() {
    let Some(c) = ctx() else { return };
    let mut found: Vec<String> = c
        .findings(&all_targets())
        .iter()
        .filter(|f| !f.roots.is_empty())
        .map(|f| c.describe(f))
        .collect();
    found.sort();
    found.dedup();
    assert!(
        found.is_empty(),
        "Rust calls code that only a replaced body reaches, which the lift left out; {FIX}:\n{}",
        found.join("\n")
    );
}

/// An always-on feature refuses the boot when a hook it needs sits in code
/// the lift left out (`hooks::Plan::install`). Every such hook is on kept
/// code or a registered Rust body, or is marked `optional()` because it
/// never runs there.
#[test]
fn required_hooks_of_always_on_features_are_on_kept_code() {
    let Some(c) = ctx() else { return };
    let roots = c.omitted_roots();
    let mut found = BTreeSet::new();
    for plan in &profile_plans() {
        // The Rust bodies boot registers for left-out entries, which a hook may wrap.
        let mut dispatch = runtime::Dispatch::default();
        crate::install_table_callbacks(&mut dispatch, c.x, &roots).unwrap();
        crate::expose_hooked_callbacks(&mut dispatch, &roots, plan).unwrap();
        let rt = runtime::Runtime::new(runtime::Guest::new(), dispatch);
        let always_on: BTreeSet<&str> = plan.features.iter().filter(|f| f.always_on).map(|f| f.id).collect();
        for chain in plan.chains.values().filter(|chain| chain.implement.is_none()) {
            let Some(owner) = c.owner(chain.addr).filter(|o| c.keep.dropped.contains_key(o)) else { continue };
            if rt.resolve_original(chain.addr).is_some() {
                continue;
            }
            for h in chain.hooks().filter(|h| !h.optional && always_on.contains(h.feature)) {
                found.insert(format!(
                    "{}: {} at {} ({:#010x}), in {owner:#010x}, left out of the lift",
                    h.feature, h.label, chain.point.name, chain.addr
                ));
            }
        }
    }
    let found: Vec<_> = found.into_iter().collect();
    assert!(found.is_empty(), "the boot refuses these hooks:\n{}", found.join("\n"));
}

// ---------------------------------------------------------------------------
// The scanner, with no image.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod scanner {
    use super::*;

    fn names(file: &str, text: &str) -> Names {
        let mut n = Names::default();
        n.add_file(file, text);
        n
    }

    #[test]
    fn literals_read_underscores_and_suffixes() {
        assert_eq!(literal("0x000b_8d30"), Some(0xb8d30));
        assert_eq!(literal("0x1cd070u32"), Some(0x1cd070));
        assert_eq!(literal("12"), None);
    }

    #[test]
    fn tokens_keep_addresses_and_drop_variables() {
        let t = tokens("if overlay { OVERLAY_LOOKUP } else { crate::a::ACTION_LOOKUP }");
        assert_eq!(t, vec![("OVERLAY_LOOKUP".into(), false), ("crate::a::ACTION_LOOKUP".into(), false)]);
        assert_eq!(tokens("points::GAME_TICK.base"), vec![("points::GAME_TICK".into(), true)]);
        assert!(tokens("call.point.base").is_empty());
        assert!(tokens("*target").is_empty());
        assert_eq!(tokens("0xb8d30"), vec![("0xb8d30".into(), false)]);
    }

    #[test]
    fn consts_and_points_resolve_through_aliases() {
        let n = names(
            "a.rs",
            "const OPEN: u32 = 0x000b_8d30;\npub const ALIAS: u32 = OPEN;\nconst VIA: u32 =\n    points::GAME_TICK.base;\n    GAME_TICK @ 0x0013_7fe0: [fn() ret 0], hot; \"x\";\n",
        );
        assert_eq!(n.expr("OPEN", "a.rs"), BTreeSet::from([0xb8d30]));
        assert_eq!(n.expr("m::ALIAS", "a.rs"), BTreeSet::from([0xb8d30]));
        assert_eq!(n.expr("points::GAME_TICK.base", "b.rs"), BTreeSet::from([0x137fe0]));
        assert_eq!(n.expr("VIA", "a.rs"), BTreeSet::from([0x137fe0]));
    }

    #[test]
    fn a_name_with_two_values_in_other_files_is_ambiguous() {
        let mut n = Names::default();
        n.add_file("a.rs", "const HIT: u32 = 0x1000;");
        n.add_file("b.rs", "const HIT: u32 = 0x2000;");
        assert_eq!(n.expr("HIT", "a.rs"), BTreeSet::from([0x1000]));
        assert!(n.expr("HIT", "c.rs").is_empty());
    }

    #[test]
    fn sites_are_found_with_their_lines() {
        let text = "fn f() {\n    cx.call(GuestCall::new(addr::OBJECT_NEW).args([1])).await;\n    Ok(TransferAbi::resume(0x31c9b4))\n    g.call(c, LOOKUP, 0x1cc0d9)\n}\n";
        let sites = find_sites("x.rs", text);
        let got: Vec<_> = sites.iter().map(|s| (s.line, s.kind, s.expr.as_str())).collect();
        assert!(got.contains(&(2, Kind::Call, "addr::OBJECT_NEW")), "{got:?}");
        assert!(got.contains(&(3, Kind::Resume, "0x31c9b4")), "{got:?}");
        assert!(got.contains(&(4, Kind::Call, "LOOKUP")), "{got:?}");
        assert!(!got.contains(&(4, Kind::Resume, "0x1cc0d9")), "{got:?}");
    }

    #[test]
    fn a_jump_enters_a_body_and_only_resume_selects_a_continuation() {
        let sites = find_sites("x.rs", "TransferAbi::jump(0x1234)\nTransferAbi::resume(0x1234)");
        // find_sites groups matches by spelling, not source order.
        let mut got: Vec<_> = sites.iter().map(|s| (s.line, s.kind, s.expr.as_str())).collect();
        got.sort_by_key(|s| s.0);
        assert_eq!(got, [(1, Kind::Call, "0x1234"), (2, Kind::Resume, "0x1234")]);
    }

    #[test]
    fn a_call_of_another_shape_is_no_site() {
        let sites = find_sites("x.rs", "rig.call(method::MARKS, json!({}));\ncx.call(thing).await;\n");
        assert!(sites.is_empty(), "{sites:?}");
        // A two-argument method call is not `g.call(c, target, ret)`.
        assert!(find_sites("x.rs", "self.call(VOLUME_QUERY, AFTER_VOLUME);").is_empty());
    }

    #[test]
    fn a_call_return_site_is_no_resume() {
        let sites = find_sites("x.rs", "g.call(c, LOOKUP, 0x1cc0d9)\n");
        let got: Vec<_> = sites.iter().map(|s| (s.kind, s.expr.as_str())).collect();
        assert_eq!(got, vec![(Kind::Call, "LOOKUP")]);
    }

    /// A HaloScript body's guest call names its entry first; the answer is
    /// no address.
    #[test]
    fn a_builtin_guest_call_names_its_entry() {
        let text = "let mut c = SoundCall::new(0x000b_b670, SoundThen::ThenIfZero { entry: X, arg: o });\n";
        let sites = find_sites("x.rs", text);
        let got: Vec<_> = sites.iter().map(|s| (s.kind, s.expr.as_str())).collect();
        assert_eq!(got, vec![(Kind::Call, "0x000b_b670")]);
    }

    #[test]
    fn differential_only_bodies_are_not_scanned_but_exist() {
        assert!(is_test_file("engine/engine/src/render/light_gather/object_shadows/caster.rs"));
        assert!(is_test_file("engine/engine/src/render/light_gather/frame.rs"));
        assert!(!is_test_file("engine/engine/src/render/light_gather/first_person_effects.rs"));
        for p in DIFFERENTIAL_ONLY {
            assert!(crates_dir().join(p.trim_end_matches('/')).exists(), "{p}");
        }
    }

    #[test]
    fn guest_call_lists_give_one_site_per_element() {
        let text = "pub const GUEST_CALLS: &[u32] =\n    &[0xb8d30, OPEN];\n";
        let sites = find_sites("x.rs", text);
        let exprs: Vec<_> = sites.iter().map(|s| (s.kind, s.expr.as_str())).collect();
        assert_eq!(exprs, vec![(Kind::List, "0xb8d30"), (Kind::List, "OPEN")]);
    }

    #[test]
    fn comments_and_test_modules_are_not_scanned() {
        let text = "// GuestCall::new(0x1000)\nfn f() { GuestCall::new(0x2000); }\n#[cfg(test)]\nmod tests {\n    fn t() { GuestCall::new(0x3000); }\n}\n";
        let live = live_text(text);
        let sites = find_sites("x.rs", &live);
        let exprs: Vec<_> = sites.iter().map(|s| s.expr.as_str()).collect();
        assert_eq!(exprs, vec!["0x2000"]);
        assert_eq!(sites[0].line, 2);
        // A `cfg(test)` item that is no module cuts nothing.
        assert!(live_text("#[cfg(test)]\nuse a::b;\nfn f() { GuestCall::new(0x4000); }\n").contains("0x4000"));
    }

    #[test]
    fn test_files_are_recognised() {
        assert!(is_test_file("engine/engine/tests/common/mod.rs"));
        assert!(is_test_file("apps/boot/src/registration/tests.rs"));
        assert!(is_test_file("engine/sim-bridge/src/x_tests.rs"));
        assert!(!is_test_file("engine/sim-bridge/src/sim_damage_update.rs"));
    }
}
