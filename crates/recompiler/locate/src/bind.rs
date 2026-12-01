//! Lane P2: what a function's callers hand it, and what the image's
//! globals hold. After the per-function walks ([`crate::summary`]), each
//! function is walked again, callers first, from the join of what its
//! callers pass at their direct calls ([`Entry`], assumption A4), and with
//! a value set for every global word whose writers are all placed
//! ([`Globals`], assumption A5). Rounds repeat until neither changes.
//!
//! `docs/recompiler/locate/locate.md` ("Across functions") has the rules.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use ir::{Control, Expr, IrFunction, Stmt, Target, Value};

use crate::domain::{Base, Si, Val};
use crate::summary::{Analysis, Summary};
use crate::walk::{Cx, FnResult, Image, Op, analyse_function};

/// What a function's callers bind its entry to, in its own terms: a
/// register or stack word they all hand it a value for that names nothing
/// of their own (an integer, a global, a pointer into the stack above its
/// entry ESP). `None` is unbound: the function's own root.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// By [`ir::Gpr::index`]; ESP is never bound.
    pub regs: [Option<Val>; 8],
    /// The stack word at entry ESP + 4 + 4i.
    pub args: Vec<Option<Val>>,
}

fn join_opt(a: Option<&Val>, b: Option<&Val>) -> Option<Val> {
    let j = a?.join(b?);
    j.set().is_some().then_some(j)
}

impl Entry {
    /// What both bind: a resource bound in only one is unbound.
    pub fn join(&self, o: &Entry) -> Entry {
        let n = self.args.len().max(o.args.len());
        fn arg(e: &Entry, i: usize) -> Option<&Val> {
            e.args.get(i).and_then(|v| v.as_ref())
        }
        Entry {
            regs: std::array::from_fn(|i| join_opt(self.regs[i].as_ref(), o.regs[i].as_ref())),
            args: (0..n).map(|i| join_opt(arg(self, i), arg(o, i))).collect(),
        }
        .trimmed()
    }

    /// Nothing is bound.
    pub fn is_empty(&self) -> bool {
        self.regs.iter().all(Option::is_none) && self.args.iter().all(Option::is_none)
    }

    fn trimmed(mut self) -> Entry {
        while self.args.last().is_some_and(Option::is_none) {
            self.args.pop();
        }
        self
    }

    /// Registers and stack words bound.
    pub fn bound(&self) -> (usize, usize) {
        (self.regs.iter().flatten().count(), self.args.iter().flatten().count())
    }
}

/// Bytes above an address that escaped (reached a register or memory)
/// whose words get no value set: a store through that pointer, plus an
/// offset, may reach them.
pub const ESCAPE_WINDOW: i64 = 0x1_0000;

/// The value set of every global word that only placed stores write
/// (assumption A5): its starting value in the image joined with every
/// value a store the analysis places on it writes. A word gets none when a
/// store places a value that is not an integer, a store of another width
/// overlaps it, an unbounded index from below may reach it, or an address
/// at or below it (within [`ESCAPE_WINDOW`]) reached a register, memory or
/// an initialised data word.
pub struct Globals<'a> {
    image: &'a dyn Image,
    stored: BTreeMap<u32, Si>,
    /// Half-open ranges with no value sets, sorted and merged.
    poisoned: Vec<(i64, i64)>,
}

impl PartialEq for Globals<'_> {
    fn eq(&self, o: &Self) -> bool {
        self.stored == o.stored && self.poisoned == o.poisoned
    }
}

impl<'a> Globals<'a> {
    /// No value sets: what the walks before P2 see.
    pub fn none(image: &'a dyn Image) -> Globals<'a> {
        Globals { image, stored: BTreeMap::new(), poisoned: vec![(i64::MIN, i64::MAX)] }
    }

    /// The value sets the stores of `results` and the image allow. A word
    /// whose stored values grew since `prev` is widened, so the rounds
    /// settle (a counter's set becomes unbounded).
    pub fn build(results: &BTreeMap<u32, FnResult>, image: &'a dyn Image, prev: Option<&Globals>) -> Globals<'a> {
        Self::build_with(results, image, prev, true, true)
    }

    fn build_with(results: &BTreeMap<u32, FnResult>, image: &'a dyn Image, prev: Option<&Globals>, escapes: bool, data: bool) -> Globals<'a> {
        let mut stored: BTreeMap<u32, Si> = BTreeMap::new();
        let mut poison: Vec<(i64, i64)> = Vec::new();
        if data {
            for p in image.data_pointers() {
                poison.push((i64::from(p), i64::from(p) + ESCAPE_WINDOW));
            }
        }
        for r in results.values() {
            for &(lo, hi) in r.escapes.iter().filter(|_| escapes) {
                poison.push((lo, hi + ESCAPE_WINDOW));
            }
            for s in r.sites.iter().filter(|s| s.op == Op::Store && !s.fs) {
                let Some(pairs) = s.addr.set() else { continue };
                let value = s.value.as_ref().and_then(Val::as_ints).filter(|_| s.bytes == 4);
                let bytes = i64::from(s.bytes.max(1));
                for (b, si) in pairs {
                    match b {
                        Base::Abs if si.bounded() && si.count() <= 64 => {
                            let mut a = si.lo;
                            loop {
                                match value {
                                    Some(v) if (0..1i64 << 32).contains(&a) => {
                                        let e = stored.entry(a as u32).or_insert(v);
                                        *e = e.join(&v);
                                        poison.push((a - 3, a));
                                        poison.push((a + 1, a + 4));
                                    }
                                    _ => poison.push((a - 3, a + bytes)),
                                }
                                if a >= si.hi || si.stride == 0 {
                                    break;
                                }
                                a += i64::from(si.stride);
                            }
                        }
                        // A wider range is an integer used as an address:
                        // a store nothing places (A5).
                        Base::Abs if si.bounded() && si.hi - si.lo <= crate::report::TIGHT => poison.push((si.lo - 3, si.hi + bytes)),
                        Base::Near(c) => poison.push((i64::from(*c), i64::from(*c) + ESCAPE_WINDOW)),
                        _ => {}
                    }
                }
            }
        }
        if let Some(p) = prev {
            for (w, s) in stored.iter_mut() {
                if let Some(old) = p.stored.get(w)
                    && old != s
                {
                    *s = Si::widen(old, s);
                }
            }
        }
        poison.sort_unstable();
        let mut merged: Vec<(i64, i64)> = Vec::with_capacity(poison.len());
        for (lo, hi) in poison {
            match merged.last_mut() {
                Some((_, mhi)) if lo <= *mhi => *mhi = (*mhi).max(hi),
                _ => merged.push((lo, hi)),
            }
        }
        Globals { image, stored, poisoned: merged }
    }

    fn poisoned(&self, a: i64) -> bool {
        let i = self.poisoned.partition_point(|(lo, _)| *lo <= a);
        i > 0 && a < self.poisoned[i - 1].1
    }

    /// The values global word `a` can hold, when it has a value set.
    pub fn get(&self, a: u32) -> Option<Si> {
        if self.poisoned(i64::from(a)) {
            return None;
        }
        let init = Si::single(i64::from(self.image.initial(a)?));
        Some(match self.stored.get(&a) {
            Some(s) => s.join(&init),
            None => init,
        })
    }
}

/// What the binding rounds did, for the residue report.
#[derive(Debug, Default, Clone)]
pub struct Binding {
    pub rounds: usize,
    /// The last round changed nothing: every binding and value set is a
    /// fixpoint.
    pub settled: bool,
    /// Functions whose entry an image word holds (may be called through a
    /// pointer).
    pub address_taken: usize,
    /// Functions entered some other way: interior entries, or a block of
    /// another function running on into them.
    pub entered_otherwise: usize,
    /// Functions walked with at least one bound resource (A4).
    pub bound_functions: usize,
    pub bound_regs: usize,
    pub bound_args: usize,
    /// Global words with a value set that some load read (A5).
    pub global_words: usize,
    /// Functions walked again, per round.
    pub walks: Vec<usize>,
    /// Seconds, per round.
    pub seconds: Vec<f64>,
}

/// Every constant an instruction of `f` uses as a value.
fn constants(f: &IrFunction, out: &mut BTreeSet<u32>) {
    fn v(x: &Value, out: &mut BTreeSet<u32>) {
        if let Value::Const { bits, .. } = x {
            out.insert(*bits as u32);
        }
    }
    fn stmts(list: &[Stmt], out: &mut BTreeSet<u32>) {
        for s in list {
            match s {
                Stmt::Assign { expr, .. } => {
                    let e: &Expr = expr;
                    e.operands().for_each(|x| v(x, out));
                }
                Stmt::WriteReg { value, .. } | Stmt::WriteEflags { value, .. } => v(value, out),
                Stmt::Store { addr, value } => {
                    v(&addr.offset, out);
                    v(value, out);
                }
                Stmt::Load { addr, .. } => v(&addr.offset, out),
                Stmt::If { then, otherwise, .. } => {
                    stmts(then, out);
                    stmts(otherwise, out);
                }
                Stmt::Repeat { body, .. } => stmts(body, out),
                Stmt::Intrinsic { args, .. } => args.iter().for_each(|x| v(x, out)),
                _ => {}
            }
        }
    }
    for i in f.insns() {
        stmts(&i.stmts, out);
        match &i.control {
            Control::Call { target: Target::Dynamic(x), .. } | Control::Jump { target: Target::Dynamic(x), .. } => v(x, out),
            _ => {}
        }
    }
}

/// Functions whose entry an image word holds (`Image::holds`) or an
/// instruction uses as a constant: a call through a pointer may reach
/// them.
pub(crate) fn address_taken(functions: &BTreeMap<u32, IrFunction>, image: &dyn Image) -> BTreeSet<u32> {
    let entries: BTreeSet<u32> = functions.keys().copied().collect();
    let mut held = image.holds(&entries);
    let mut consts = BTreeSet::new();
    for f in functions.values() {
        constants(f, &mut consts);
    }
    held.extend(consts.intersection(&entries));
    held
}

/// The functions an unresolved indirect call may reach under assumption
/// A7: those whose entry an aligned word of a data section holds
/// (`Image::data_holds`) or an instruction uses as a constant.
pub(crate) fn pointer_targets(functions: &BTreeMap<u32, IrFunction>, image: &dyn Image) -> BTreeSet<u32> {
    let entries: BTreeSet<u32> = functions.keys().copied().collect();
    let mut held = image.data_holds(&entries);
    let mut consts = BTreeSet::new();
    for f in functions.values() {
        constants(f, &mut consts);
    }
    held.extend(consts.intersection(&entries));
    held
}

/// Rounds a binding gets to settle.
const ROUNDS: usize = 4;

/// Walk every function again from what its callers bind and with the
/// globals' value sets, callers first, until nothing changes. `order` is
/// the call graph's components, callees first; `succ` each function's
/// direct callees and tail targets; `summaries` the per-function walks'
/// summaries, which stay what callers apply (they hold for any entry).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    a: &mut Analysis,
    functions: &BTreeMap<u32, IrFunction>,
    image: &dyn Image,
    kernel: &BTreeMap<u32, u32>,
    order: &[Vec<u32>],
    succ: &BTreeMap<u32, Vec<u32>>,
    summaries: &BTreeMap<u32, Summary>,
    taken: &BTreeSet<u32>,
) {
    let mut stats = Binding::default();
    // Functions whose callers the call graph may not show.
    let entries: BTreeSet<u32> = functions.keys().copied().collect();
    let held = taken.clone();
    stats.address_taken = held.len();
    let mut open: BTreeSet<u32> = held;
    let mut otherwise: BTreeSet<u32> = functions.iter().filter(|(_, f)| !f.interior_entries.is_empty()).map(|(pc, _)| *pc).collect();
    for r in a.results.values() {
        otherwise.extend(r.outside.iter().filter(|t| entries.contains(t)));
    }
    stats.entered_otherwise = otherwise.difference(&open).count();
    open.extend(otherwise);

    let mut callers: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&f, ts) in succ {
        for &t in ts {
            callers.entry(t).or_default().push(f);
        }
    }
    let mut comp: BTreeMap<u32, usize> = BTreeMap::new();
    for (i, scc) in order.iter().enumerate() {
        for &f in scc {
            comp.insert(f, i);
        }
    }
    // A caller in the callee's own component hands what its walk without
    // bindings found: that walk holds for any entry.
    let first: BTreeMap<u32, BTreeMap<u32, Entry>> = a.results.iter().map(|(&f, r)| (f, r.captures.clone())).collect();
    let none = BTreeSet::new();
    let trace = std::env::var_os("LOCATE_TRACE").is_some();
    macro_rules! trace {
        ($($t:tt)*) => {{
            use std::io::Write as _;
            if let Some(p) = std::env::var_os("LOCATE_TRACE")
                && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p)
            {
                let _ = writeln!(f, $($t)*);
            }
        }};
    }
    let mut globals = Globals::build(&a.results, image, None);
    if trace {
        let live = |g: &Globals| g.stored.keys().filter(|w| g.get(**w).is_some()).count();
        let all = Globals::build_with(&a.results, image, None, false, false);
        let esc = Globals::build_with(&a.results, image, None, true, false);
        let dat = Globals::build_with(&a.results, image, None, false, true);
        trace!(
            "locate: {} open, {} poisoned ranges, {} stored words; with a set: {} (stores only {}, + escapes {}, + data pointers {})",
            open.len(),
            globals.poisoned.len(),
            globals.stored.len(),
            live(&globals),
            live(&all),
            live(&esc),
            live(&dat)
        );
        let mut wide = all.poisoned.clone();
        wide.sort_by_key(|(lo, hi)| lo - hi);
        trace!("locate: widest poisoned (stores only) {:x?}", &wide[..wide.len().min(6)]);
        // Which poison covers the stored words.
        let mut cats: BTreeMap<&str, usize> = BTreeMap::new();
        let words: Vec<u32> = all.stored.keys().copied().filter(|w| image.initial(*w).is_some()).collect();
        let mut src: Vec<(i64, i64, &str)> = Vec::new();
        for p in image.data_pointers() {
            src.push((i64::from(p), i64::from(p) + ESCAPE_WINDOW, "data pointer"));
        }
        for r in a.results.values() {
            for &(lo, hi) in &r.escapes {
                src.push((lo, hi + ESCAPE_WINDOW, "escape"));
            }
            for s in r.sites.iter().filter(|s| s.op == Op::Store && !s.fs) {
                let value = s.value.as_ref().and_then(Val::as_ints).filter(|_| s.bytes == 4);
                for (b, si) in s.addr.set().unwrap_or(&[]) {
                    match b {
                        Base::Abs if si.bounded() && si.count() <= 64 => {
                            for k in 0..si.count() as i64 {
                                let a = si.lo + k * i64::from(si.stride);
                                if value.is_none() {
                                    src.push((a - 3, a + i64::from(s.bytes), if s.bytes == 4 { "a non-integer value" } else { "another width" }));
                                }
                            }
                        }
                        Base::Abs if si.bounded() && si.hi - si.lo <= crate::report::TIGHT => src.push((si.lo - 3, si.hi + 4, "an indexed range")),
                        Base::Near(c) => src.push((i64::from(*c), i64::from(*c) + ESCAPE_WINDOW, "an unbounded index")),
                        _ => {}
                    }
                }
            }
        }
        for w in &words {
            let w = i64::from(*w);
            let mut hit: BTreeSet<&str> = BTreeSet::new();
            for (lo, hi, c) in &src {
                if *lo <= w && w < *hi {
                    hit.insert(c);
                }
            }
            for c in hit {
                *cats.entry(c).or_default() += 1;
            }
        }
        trace!("locate: {} stored words with a starting value; covered by: {cats:?}", words.len());
        let mut wide_stores = Vec::new();
        for r in a.results.values() {
            for s in r.sites.iter().filter(|s| s.op == Op::Store && !s.fs) {
                for (b, si) in s.addr.set().unwrap_or(&[]) {
                    if *b == Base::Abs && si.bounded() && si.hi - si.lo > 0x1000 && si.hi - si.lo <= crate::report::TIGHT {
                        wide_stores.push((s.function, s.pc, si.lo, si.hi, si.stride));
                    }
                }
            }
        }
        wide_stores.sort_by_key(|(_, _, lo, hi, _)| lo - hi);
        trace!("locate: {} stores with an absolute range wider than 4 KiB: {:x?}", wide_stores.len(), &wide_stores[..wide_stores.len().min(12)]);
        for w in all.stored.keys().skip(2000).take(8) {
            trace!("locate: word {w:#x} initial {:?} poisoned {} ro {:?}", image.initial(*w), all.poisoned(i64::from(*w)), image.read_only(*w, 4));
        }
    }
    for _ in 0..ROUNDS {
        let t0 = Instant::now();
        stats.rounds += 1;
        let mut walks = 0;
        for scc in order.iter().rev() {
            for &f in scc {
                let entry = if open.contains(&f) {
                    Entry::default()
                } else {
                    let mut e: Option<Entry> = None;
                    for c in callers.get(&f).into_iter().flatten() {
                        let caps = if comp.get(c) == comp.get(&f) { first.get(c) } else { a.results.get(c).map(|r| &r.captures) };
                        if let Some(cap) = caps.and_then(|m| m.get(&f)) {
                            e = Some(match e {
                                None => cap.clone(),
                                Some(x) => x.join(cap),
                            });
                        }
                    }
                    e.unwrap_or_default().trimmed()
                };
                let prev = &a.results[&f];
                let same_entry = prev.entry.as_ref().map_or(entry.is_empty(), |p| *p == entry);
                let same_globals = prev.globals_read.iter().all(|(w, seen)| globals.get(*w) == *seen);
                if same_entry && same_globals {
                    continue;
                }
                walks += 1;
                let bind = (!entry.is_empty()).then_some(&entry);
                let cx = Cx { summaries, bottom: &none, sigs: &a.sigs, image, kernel, entry: bind, globals: Some(&globals), kept: a.passes.kept };
                let mut r = analyse_function(&functions[&f], &cx);
                // Callers apply the summary that holds for any entry.
                r.summary = prev.summary.clone();
                a.results.insert(f, r);
            }
        }
        // A call through a pointer the bindings resolved is a caller the
        // call graph does not show.
        let mut opened = false;
        for r in a.results.values() {
            for s in r.sites.iter().filter(|s| matches!(s.op, Op::Call | Op::Jump) && s.kernel.is_none()) {
                for t in s.targets.iter().flatten() {
                    if entries.contains(t) && open.insert(*t) {
                        opened = true;
                    }
                }
            }
        }
        let next = Globals::build(&a.results, image, Some(&globals));
        stats.walks.push(walks);
        stats.seconds.push(t0.elapsed().as_secs_f64());
        if trace {
            let changed = next.stored.iter().filter(|(w, s)| globals.stored.get(w) != Some(s)).count();
            trace!(
                "locate: round {} walked {walks} in {:.1} s; {changed} stored words changed, poison {} -> {} ranges, opened {opened}",
                stats.rounds,
                t0.elapsed().as_secs_f64(),
                globals.poisoned.len(),
                next.poisoned.len()
            );
        }
        let settled = next == globals && !opened;
        globals = next;
        if settled {
            stats.settled = true;
            break;
        }
    }
    let mut words = BTreeSet::new();
    for r in a.results.values() {
        if let Some(e) = &r.entry {
            let (regs, args) = e.bound();
            stats.bound_functions += 1;
            stats.bound_regs += regs;
            stats.bound_args += args;
        }
        words.extend(r.globals_read.iter().filter(|(_, v)| v.is_some()).map(|(w, _)| *w));
    }
    stats.global_words = words.len();
    a.binding = stats;
}
