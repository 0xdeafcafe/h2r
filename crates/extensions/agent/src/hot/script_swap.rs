//! `hs.swap`: changed level scripts put into the running level without
//! loading it (docs/formats/hs/script-swap.md).
//!
//! The game's script tables are the scenario tag's, in guest memory, and
//! the machine that runs them is a Rust copy the engine makes from there
//! (`engine::hs_runtime`). A swap, at one boundary:
//!
//! 1. compiles the source against the tables the game holds
//!    ([`hs::swap::plan`]), which refuses what a running level cannot take
//!    before anything is written;
//! 2. writes the new nodes, strings and roots in place. A table with no
//!    room left goes to the edit arena and its pair is repointed;
//! 3. saves the machine's state, settles the changed scripts' threads in
//!    it ([`hs::vm::VmState::swap_script`]) and gives it back, which makes
//!    the engine read the tables again.
//!
//! When the engine does not take them, every byte and pair is put back and
//! the machine with it.

use std::sync::{Arc, Mutex};

use agent_proto::hs::{SWAP, Stands, SwapParams, SwapResult, SwapThreads, Swapped};
use agent_proto::sim::{REFUSED, SessionView};
use agent_proto::{RpcError, code};
use engine::{hs_runtime, hs_syntax};
use guest_layout::datum::DatumArray;
use guest_layout::{GuestMemory, MemFault, points};
use hot_tags::Editor;
use hot_tags::arena::{self, Claim};
use hs::swap::{Plan, Refusal};
use hs::table_writes;
use hs::vm::{Stands as Stand, Threads, VmState};
use hs::{Catalog, Learnt, Naming, Options, Scenario};
use runtime::Guest;
use serde_json::{Value, json};

use super::{WithGuest, edit_error, invalid, permit, with};
use crate::{Access, Agent};

/// Longest source, in bytes.
const MAX_SOURCE: usize = 1 << 20;
/// Bytes of the scenario tag the script tables' pairs are in.
const HEADER: usize = 0x240;
/// The pairs' places in it.
const NODES: u32 = 0x238;
const STRINGS: u32 = 0x1b0;
const SCRIPTS: u32 = 0x1b8;
/// Addresses below this hold the program's code.
const CODE_END: u32 = 0x0040_0000;

fn refused(why: impl Into<String>) -> RpcError {
    let why = why.into();
    RpcError { code: REFUSED, message: why.clone(), data: Some(json!({"why": why, "reload": true})) }
}

fn unread(e: MemFault) -> RpcError {
    RpcError::new(code::UNAVAILABLE, format!("the level's scripts are unreadable at {:#010x}", e.addr))
}

/// The running level: its memory, and room for a table that outgrew its
/// place.
trait Level {
    fn memory(&mut self) -> &mut Guestish<'_>;
    /// An address for `count` elements of `stride` bytes, which the pair at
    /// `root` will name.
    fn take(&mut self, root: u32, stride: u32, count: u32) -> Result<u32, String>;
    /// Nothing names the block at `at` any more. One that was never taken
    /// is the level's own and stays.
    fn give_back(&mut self, at: u32);
}

/// The memory a swap reads and writes: the game's, or a test's.
type Guestish<'a> = dyn GuestMemory + 'a;

/// The machine that runs the scripts.
trait Machine {
    /// Why it cannot be changed at this boundary.
    fn busy(&self) -> Option<String>;
    /// Its state, empty with no scripts loaded.
    fn save(&self) -> Vec<u8>;
    /// Read the tables again, with this state on them.
    fn restore(&mut self, m: &Guestish<'_>, state: &[u8]) -> Result<(), String>;
}

struct Engine;

impl Machine for Engine {
    fn busy(&self) -> Option<String> {
        hs_runtime::inspect(|vm| vm.pending().is_some() || vm.calls_in_flight().next().is_some())?
            .then(|| "a script is in the middle of a call to the game: try again".to_owned())
    }
    fn save(&self) -> Vec<u8> {
        hs_runtime::save()
    }
    fn restore(&mut self, m: &Guestish<'_>, state: &[u8]) -> Result<(), String> {
        hs_runtime::restore(m, state)
    }
}

/// The builtin table with what the engine adds, as its own machine reads it.
fn catalog(m: &Guestish<'_>, running: &Scenario) -> Result<Catalog, RpcError> {
    let read = reader(m);
    let mut catalog = Catalog::from_memory(&read, &|at| (0x1000..CODE_END).contains(&at))
        .map_err(|e| RpcError::new(code::UNAVAILABLE, format!("the builtin table does not read: {e}")))?
        .with_host_builtins();
    catalog.observe(running).map_err(|e| refused(format!("the running level's scripts do not read: {e}")))?;
    Ok(catalog)
}

fn reader<'a>(m: &'a Guestish<'_>) -> impl Fn(u32, usize) -> hs::Result<Vec<u8>> + 'a {
    move |at, len| {
        let mut bytes = vec![0; len];
        m.read(at, &mut bytes).map_err(|e| hs::Error::Invalid(format!("unreadable at {:#010x}", e.addr)))?;
        Ok(bytes)
    }
}

fn problems(messages: &[hs::Message]) -> RpcError {
    let rows: Vec<Value> = messages
        .iter()
        .map(|m| json!({"line": m.line, "column": m.column, "span": [m.start, m.end], "code": m.code, "text": m.text}))
        .collect();
    let first = messages.first().map(ToString::to_string).unwrap_or_default();
    let message = match messages.len() {
        0 | 1 => first,
        n => format!("{first} (and {} more)", n - 1),
    };
    RpcError { code: code::INVALID_PARAMS, message, data: Some(json!({"problems": rows})) }
}

fn compiled(running: &Scenario, catalog: &Catalog, p: &SwapParams) -> Result<Plan, RpcError> {
    let learnt = Learnt::from_names("the editor", p.builtins.iter().map(|(&i, name)| (i, name.clone())));
    let naming = Naming::of(catalog, &learnt, None);
    let resolve = |_: u16, ty: &str, token: &[u8]| {
        p.names.iter().find(|n| n.ty == ty && n.name.as_bytes() == token).map(|n| n.value)
    };
    let options = Options { naming: Some(&naming), resolve: Some(&resolve), ..Options::default() };
    hs::swap::plan(running, catalog, &p.source, &options).map_err(|e| match e {
        Refusal::Problems(messages) => problems(&messages),
        Refusal::Cannot(why) => refused(why),
    })
}

fn words(stand: Stand) -> Stands {
    match stand {
        Stand::NoThread => Stands::WhenCalled,
        Stand::StartsAgain => Stands::StartsAgain,
        Stand::Finishing => Stands::Finishing,
        Stand::Asleep => Stands::Asleep,
        Stand::Finished => Stands::Finished,
    }
}

fn threads(p: &SwapParams) -> Threads {
    match p.threads {
        SwapThreads::StartAgain => Threads::StartAgain,
        SwapThreads::Finish => Threads::Finish,
    }
}

/// The scripts asked for that the level has as they are: those with a
/// thread run once more.
fn run_again(state: &mut VmState, plan: &Plan, p: &SwapParams) -> Vec<Swapped> {
    let mut out = Vec::new();
    for (i, script) in plan.scenario.scripts().iter().enumerate() {
        let Some(name) = script.name().ok().filter(|n| plan.unchanged.iter().any(|u| u == n)) else { continue };
        let stands = words(state.swap_script(i as u16, threads(p), true));
        if stands != Stands::WhenCalled {
            out.push(Swapped { name: name.to_owned(), added: false, stands, inside: Vec::new() });
        }
    }
    out
}

/// The changed scripts' threads in `state`.
fn settle(state: &mut VmState, plan: &Plan, p: &SwapParams) -> Result<Vec<Swapped>, RpcError> {
    let threads = threads(p);
    let name = |i: u16| {
        plan.scenario.scripts().get(usize::from(i)).and_then(|s| s.name().ok()).unwrap_or_default().to_owned()
    };
    plan.scripts
        .iter()
        .map(|c| {
            let stands = if c.added {
                match state.start_new_script(c.index, c.kind) {
                    Some(true) if c.kind == 1 => Stands::Asleep,
                    Some(true) => Stands::Starts,
                    Some(false) => return Err(refused(format!("{} needs a thread, and the running level has none left", c.name))),
                    None => Stands::WhenCalled,
                }
            } else {
                words(state.swap_script(c.index, threads, p.run_finished))
            };
            let inside = state.inside(&c.was, c.index).into_iter().map(name).collect();
            Ok(Swapped { name: c.name.clone(), added: c.added, stands, inside })
        })
        .collect()
}

/// What a swap wrote, to put back.
#[derive(Default)]
struct Written {
    /// `(address, bytes before)`, in the order written.
    before: Vec<(u32, Vec<u8>)>,
    taken: Vec<u32>,
}

impl Written {
    fn write(&mut self, m: &mut Guestish<'_>, at: u32, bytes: &[u8]) -> Result<(), MemFault> {
        let mut before = vec![0; bytes.len()];
        m.read(at, &mut before)?;
        self.before.push((at, before));
        m.write(at, bytes)
    }

    fn put_back(self, level: &mut dyn Level) -> Result<(), MemFault> {
        for (at, bytes) in self.before.into_iter().rev() {
            level.memory().write(at, &bytes)?;
        }
        for at in self.taken {
            level.give_back(at);
        }
        Ok(())
    }
}

/// The syntax array's record of which slots are live, made again from the
/// scenario's nodes as the level's load makes it (`0x16b6b0`): the guest's
/// own evaluators read nodes through it.
fn attach_nodes(m: &mut Guestish<'_>, base: u32) -> Result<(), MemFault> {
    let array = m.u32(hs_syntax::NODES)?;
    if array == 0 {
        return Ok(());
    }
    let (count, at) = (m.u32(base + NODES)?, m.u32(base + NODES + 4)?);
    DatumArray::at(array).attach(m, count as i32, at)
}

/// Lay `plan`'s tables over the running ones. Returns the names of those
/// that moved, and the arena blocks nothing names any more.
fn lay(level: &mut dyn Level, base: u32, running: &Scenario, plan: &mut Plan, written: &mut Written) -> Result<(Vec<String>, Vec<u32>), RpcError> {
    let mut header = vec![0; HEADER];
    level.memory().read(base, &mut header).map_err(unread)?;
    let pair = |field: u32| u32::from_le_bytes(header[field as usize + 4..field as usize + 8].try_into().expect("four bytes"));
    let full = |what: &str, why: String| refused(format!("the {what} outgrew the running level and there is no room to move them: {why}"));
    let take = |level: &mut dyn Level, written: &mut Written, field: u32, stride: u32, count: usize, what: &str| {
        let at = level.take(base + field, stride, count as u32).map_err(|why| full(what, why))?;
        written.taken.push(at);
        Ok::<_, RpcError>(at)
    };
    // The strings first: their place is in the new nodes.
    let length = plan.scenario.strings().len();
    let strings = if length > running.strings().len() {
        Some(take(level, written, STRINGS, 1, length, "scripts' text")?)
    } else {
        None
    };
    plan.place_strings(strings.unwrap_or(pair(STRINGS)), strings.is_some());
    let writes = table_writes::writes(&header, base, running, &plan.scenario).map_err(|e| refused(e.to_string()))?;
    let (mut moved, mut left) = (Vec::new(), Vec::new());
    for grown in writes.grown {
        let field = grown.root - base;
        let what = match field {
            NODES => "scripts",
            STRINGS => "text",
            SCRIPTS => "list of scripts",
            _ => return Err(refused("a table other than the scripts' would have to grow")),
        };
        let at = match strings.filter(|_| field == STRINGS) {
            Some(at) => at,
            None => take(level, written, field, (grown.bytes.len() / grown.count as usize) as u32, grown.count as usize, what)?,
        };
        written.write(level.memory(), at, &grown.bytes).map_err(unread)?;
        let mut to = grown.count.to_le_bytes().to_vec();
        to.extend_from_slice(&at.to_le_bytes());
        written.write(level.memory(), grown.root, &to).map_err(unread)?;
        // A value of a global may still name text where it was.
        if field != STRINGS {
            left.push(pair(field));
        }
        moved.push(what.to_owned());
    }
    for (at, bytes) in writes.patches {
        written.write(level.memory(), at, &bytes).map_err(unread)?;
    }
    Ok((moved, left))
}

/// `hs.swap` at this boundary.
fn swap(level: &mut dyn Level, machine: &mut dyn Machine, p: &SwapParams, tick: u64) -> Result<SwapResult, RpcError> {
    let base = level.memory().u32(points::SCENARIO.base).map_err(unread)?;
    let state = machine.save();
    if base == 0 || state.is_empty() {
        return Err(RpcError::new(code::UNAVAILABLE, "no level's scripts are running"));
    }
    if let Some(why) = machine.busy() {
        return Err(RpcError::new(code::UNAVAILABLE, why));
    }
    let m = level.memory();
    let running = Scenario::read_memory(base, &reader(m)).map_err(|e| refused(format!("the running level's scripts do not read: {e}")))?;
    let mut plan = compiled(&running, &catalog(m, &running)?, p)?;
    let mut next = VmState::decode(&state).map_err(|e| refused(e.to_string()))?;
    let mut scripts = settle(&mut next, &plan, p)?;
    let again = if p.run_finished { run_again(&mut next, &plan, p) } else { Vec::new() };
    let runs_again = !again.is_empty();
    scripts.extend(again);
    let mut result = SwapResult {
        applied: false,
        tick,
        scripts,
        globals: std::mem::take(&mut plan.globals),
        unchanged: std::mem::take(&mut plan.unchanged),
        nodes: plan.new_nodes.len(),
        free_nodes: plan.free_nodes,
        moved: Vec::new(),
    };
    if p.check {
        return Ok(result);
    }
    if plan.new_nodes.is_empty() {
        if runs_again {
            machine.restore(level.memory(), &next.encode()).map_err(|why| refused(format!("the running level did not start them: {why}")))?;
            result.applied = true;
        }
        return Ok(result);
    }
    let mut written = Written::default();
    let done = lay(level, base, &running, &mut plan, &mut written).and_then(|laid| {
        attach_nodes(level.memory(), base).map_err(unread)?;
        machine.restore(level.memory(), &next.encode()).map_err(|why| refused(format!("the running level did not take them: {why}")))?;
        Ok(laid)
    });
    match done {
        Ok((moved, left)) => {
            for at in left {
                level.give_back(at);
            }
            result.moved = moved;
            result.applied = true;
            Ok(result)
        }
        Err(e) => {
            // As it was: the tables, their record and the machine on them.
            written.put_back(level).and_then(|()| attach_nodes(level.memory(), base)).map_err(unread)?;
            machine.restore(level.memory(), &state).map_err(|why| {
                RpcError::new(code::UNAVAILABLE, format!("{}. The level's scripts could not be put back ({why}): load the level again", e.message))
            })?;
            Err(e)
        }
    }
}

/// The game's level, with the edit arena for room.
struct InGame<'a> {
    guest: &'a mut Guest,
    arena: Option<arena::Shared>,
    /// The scenario's datum: whose blocks they are.
    tag: u32,
}

impl Level for InGame<'_> {
    fn memory(&mut self) -> &mut Guestish<'_> {
        self.guest
    }

    fn take(&mut self, root: u32, stride: u32, count: u32) -> Result<u32, String> {
        let shared = self.arena.clone().ok_or("this game has no edit arena")?;
        let claim = Claim { tag: self.tag, root, stride, capacity: count };
        arena::lock(&shared).alloc(self.guest, claim).map(|e| e.at).map_err(|full| full.why)
    }

    fn give_back(&mut self, at: u32) {
        if let Some(shared) = &self.arena {
            arena::lock(shared).free(at);
        }
    }
}

fn params(v: &Value) -> Result<SwapParams, RpcError> {
    let p: SwapParams = serde_json::from_value(v.clone()).map_err(|e| invalid(format!("{SWAP}: {e}")))?;
    if p.source.trim().is_empty() {
        return Err(invalid("source is empty: give the scripts to swap"));
    }
    if p.source.len() > MAX_SOURCE {
        return Err(invalid(format!("source is over {MAX_SOURCE} bytes")));
    }
    Ok(p)
}

pub(super) fn add_methods<S>(agent: &Agent, editor: &Arc<Mutex<Editor>>, guest: &WithGuest, session: &Arc<S>)
where
    S: Fn(&Guest, &crate::GameCtx<'_>) -> SessionView + Send + Sync + 'static,
{
    let (ed, g, probe) = (Arc::clone(editor), Arc::clone(guest), Arc::clone(session));
    agent.refuse_while_loading(SWAP);
    agent.add_game_method(SWAP, Access::Act, move |v, ctx| {
        let p = params(&v)?;
        let mut ed = ed.lock().unwrap_or_else(|e| e.into_inner());
        let tick = ctx.at.tick.unwrap_or(0);
        let done = with(&g, |g| {
            ed.at_epoch(g, ctx.epoch, ctx.map_epoch).map_err(edit_error)?;
            permit(probe(g, ctx), &v, ctx.epoch)?;
            ed.bind_arena(g);
            let tag = hot_tags::index::index(g).map_err(|e| RpcError::new(code::UNAVAILABLE, e))?.scenario;
            let mut level = InGame { guest: g, arena: ed.shared_arena(), tag };
            swap(&mut level, &mut Engine, &p, tick)
        })?;
        let mut reply = serde_json::to_value(&done).expect("hs.swap serialises");
        reply["line"] = json!(done.line());
        Ok(reply)
    });
}

#[cfg(test)]
#[path = "script_swap_tests.rs"]
mod tests;
