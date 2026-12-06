//! The running game's recent builtin calls: a ring the VM fills through
//! [`hs::vm::Engine::traced`] (every engine-facing call once its arguments
//! are in, and `wake` and `sleep_forever` with the script they name), for
//! the agent API's `hs.calls` (docs/extensions/agent/agent-api-input.md).
//!
//! The ring is the process's, not the game's: a checkpoint revert puts the
//! VM back but leaves the ring, so a cutscene's calls stay readable after
//! the revert that ends it. A new map's initialisation empties it.
use hs::vm::{Cell, Traced, Vm};
use std::collections::VecDeque;
use std::sync::Mutex;

/// Calls the ring keeps; the oldest go first.
pub const CAPACITY: usize = 4096;
/// Arguments kept per call; a builtin with more keeps its first ones.
const ARGUMENTS: usize = 8;

/// One call as the VM made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    /// Its place in the map's calls, from 0.
    pub seq: u64,
    /// The game tick it ran on (`[[0x510c54] + 8]`).
    pub tick: i32,
    pub thread: u16,
    pub script: Option<u16>,
    pub within: Option<u16>,
    /// The builtin's catalog index.
    pub index: u16,
    /// What the builtin returned, as cell bits: `None` while the call is in
    /// flight, or for a call that never returns a value (`wake`, a failure).
    /// Read it against the builtin's return type ([`Named::result`]).
    pub result: Option<u32>,
    count: u8,
    arguments: [(u16, u32); ARGUMENTS],
}

impl Call {
    /// (parameter type, cell bits) of each argument kept.
    pub fn arguments(&self) -> &[(u16, u32)] {
        &self.arguments[..usize::from(self.count)]
    }
}

/// The calls kept, oldest first, and the next call's `seq`.
#[derive(Default)]
pub struct Ring {
    calls: VecDeque<Call>,
    next: u64,
}

impl Ring {
    pub const fn new() -> Self {
        Self { calls: VecDeque::new(), next: 0 }
    }

    /// Empty the ring and number from 0 again.
    pub fn clear(&mut self) {
        self.calls.clear();
        self.next = 0;
    }

    /// Keep `call`, made on `tick`; past [`CAPACITY`] the oldest goes.
    pub fn record(&mut self, tick: i32, call: &Traced<'_>) {
        let mut arguments = [(0, 0); ARGUMENTS];
        let count = call.arguments.len().min(ARGUMENTS);
        for (i, slot) in arguments.iter_mut().enumerate().take(count) {
            *slot = (call.parameters.get(i).copied().unwrap_or(0), call.arguments[i].0);
        }
        let seq = self.next;
        self.next += 1;
        if self.calls.len() == CAPACITY {
            self.calls.pop_front();
        }
        self.calls.push_back(Call {
            seq,
            tick,
            thread: call.thread,
            script: call.script,
            within: call.within,
            index: call.index,
            result: None,
            count: count as u8,
            arguments,
        });
    }

    /// Set the result of the newest call of `thread` and builtin `index`
    /// that has none. The call is the last one the VM reported for them, so
    /// the scan from the back ends at once; one that fell out of the ring
    /// is left alone.
    pub fn returned(&mut self, thread: u16, index: u16, value: u32) {
        if let Some(call) =
            self.calls.iter_mut().rev().find(|c| c.thread == thread && c.index == index && c.result.is_none())
        {
            call.result = Some(value);
        }
    }

    /// The kept calls with `seq` at or after `since`, oldest first, and the
    /// `seq` the next call will have.
    pub fn since(&self, since: u64) -> (Vec<Call>, u64) {
        (self.calls.iter().filter(|c| c.seq >= since).copied().collect(), self.next)
    }
}

static RING: Mutex<Ring> = Mutex::new(Ring::new());

fn ring() -> std::sync::MutexGuard<'static, Ring> {
    RING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Empty the process's ring (a new map).
pub fn clear() {
    ring().clear();
}

/// Keep `call`, made on `tick`, in the process's ring.
pub fn record(tick: i32, call: &Traced<'_>) {
    ring().record(tick, call);
}

/// [`Ring::returned`] on the process's ring.
pub fn returned(thread: u16, index: u16, value: u32) {
    ring().returned(thread, index, value);
}

/// [`Ring::since`] of the process's ring.
pub fn since(since: u64) -> (Vec<Call>, u64) {
    ring().since(since)
}

/// A call with its names, read against the loaded map's tables.
#[derive(Debug, Clone, PartialEq)]
pub struct Named {
    pub call: Call,
    /// The builtin's name, as the map's tokens spell it (`None` for one no
    /// map names).
    pub builtin: Option<String>,
    pub script: Option<String>,
    pub within: Option<String>,
    /// Each argument in words: a number, a boolean, `none`, a script's
    /// name, a string's text, or the cell's bits in hex.
    pub arguments: Vec<String>,
    /// What it returned, typed; `None` while in flight and for a void builtin.
    pub result: Option<Value>,
}

/// A builtin's return value, by its declared type.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Boolean(bool),
    Short(i16),
    Long(i32),
    Real(f32),
    /// A string or string id, as text.
    Text(String),
    /// An object handle, or any other handle type; `None` for the none handle.
    Handle(Option<u32>),
}

impl Value {
    /// The type's name for the API: `boolean`, `short`, `long`, `real`,
    /// `string` or `object`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Boolean(_) => "boolean",
            Self::Short(_) => "short",
            Self::Long(_) => "long",
            Self::Real(_) => "real",
            Self::Text(_) => "string",
            Self::Handle(_) => "object",
        }
    }
}

/// `bits` as a value of return type `ty`; `None` for void.
fn value(vm: &Vm<'_>, ty: u16, bits: u32) -> Option<Value> {
    use hs::vm::HsType;
    Some(match HsType(ty) {
        HsType::VOID => return None,
        HsType::BOOLEAN => Value::Boolean(bits as u8 != 0),
        HsType::REAL => Value::Real(f32::from_bits(bits)),
        HsType::SHORT => Value::Short(bits as u16 as i16),
        HsType::LONG => Value::Long(bits as i32),
        HsType::STRING | HsType::STRING_ID => Value::Text(
            vm.string(Cell(bits)).map_or_else(|| format!("{bits:#010x}"), |t| String::from_utf8_lossy(t).into_owned()),
        ),
        _ => Value::Handle((bits != u32::MAX).then_some(bits)),
    })
}

fn script_name(vm: &Vm<'_>, index: u16) -> String {
    vm.scenario()
        .scripts()
        .get(usize::from(index))
        .and_then(|s| s.name().ok())
        .map_or_else(|| format!("script {index}"), str::to_owned)
}

/// One argument in words.
pub fn describe(vm: &Vm<'_>, ty: u16, bits: u32) -> String {
    use hs::vm::HsType;
    match HsType(ty) {
        HsType::BOOLEAN => (bits as u8 != 0).to_string(),
        HsType::REAL => f32::from_bits(bits).to_string(),
        HsType::SHORT => (bits as u16 as i16).to_string(),
        HsType::LONG => (bits as i32).to_string(),
        HsType::SCRIPT => script_name(vm, bits as u16),
        HsType::STRING => vm
            .string(Cell(bits))
            .map_or_else(|| format!("{bits:#010x}"), |t| format!("{:?}", String::from_utf8_lossy(t))),
        _ if bits == u32::MAX => "none".to_owned(),
        _ => format!("{bits:#010x}"),
    }
}

/// Name `call`'s builtin, scripts and arguments.
pub fn name(vm: &Vm<'_>, call: Call) -> Named {
    Named {
        call,
        builtin: vm.catalog().function(call.index).ok().and_then(|f| f.name()).map(str::to_owned),
        script: call.script.map(|s| script_name(vm, s)),
        within: call.within.map(|s| script_name(vm, s)),
        arguments: call.arguments().iter().map(|&(ty, bits)| describe(vm, ty, bits)).collect(),
        result: call.result.and_then(|bits| {
            let ty = vm.catalog().function(call.index).ok()?.return_type();
            value(vm, ty, bits)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn traced<'a>(index: u16, parameters: &'a [u16], arguments: &'a [Cell]) -> Traced<'a> {
        Traced { thread: 3, script: Some(1), within: Some(2), index, parameters, arguments }
    }

    #[test]
    fn calls_are_kept_in_order_with_their_tick_and_scripts() {
        let mut r = Ring::new();
        r.record(10, &traced(22, &[10], &[Cell(5)]));
        let real = 1.0f32.to_bits();
        r.record(11, &traced(597, &[0x24, 50, 6], &[Cell(0xe1f0_0012), Cell::NONE, Cell(real)]));
        let (kept, next) = r.since(0);
        assert_eq!(next, 2);
        assert_eq!(kept.len(), 2);
        assert_eq!((kept[0].seq, kept[0].tick, kept[0].index), (0, 10, 22));
        assert_eq!((kept[0].thread, kept[0].script, kept[0].within), (3, Some(1), Some(2)));
        assert_eq!(kept[0].arguments(), [(10, 5)]);
        assert_eq!(kept[1].arguments(), [(0x24, 0xe1f0_0012), (50, u32::MAX), (6, real)]);
        let (later, _) = r.since(1);
        assert_eq!(later.iter().map(|c| c.seq).collect::<Vec<_>>(), [1], "since skips what was read");
    }

    #[test]
    fn a_call_carries_its_result_once_it_returns() {
        let mut r = Ring::new();
        r.record(1, &traced(10, &[], &[]));
        r.record(1, &Traced { thread: 4, ..traced(11, &[], &[]) });
        assert_eq!(r.since(0).0[0].result, None, "in flight");
        r.returned(3, 10, 0);
        r.returned(4, 10, 9); // another thread's builtin: no such call
        let (kept, _) = r.since(0);
        assert_eq!((kept[0].result, kept[1].result), (Some(0), None));
        r.record(2, &traced(10, &[], &[]));
        r.returned(3, 10, 1);
        let (kept, _) = r.since(0);
        assert_eq!((kept[0].result, kept[2].result), (Some(0), Some(1)), "the newest without one");
    }

    #[test]
    fn a_full_ring_drops_the_oldest_and_a_clear_numbers_from_zero() {
        let mut r = Ring::new();
        for tick in 0..CAPACITY as i32 + 5 {
            r.record(tick, &traced(28, &[], &[]));
        }
        let (kept, next) = r.since(0);
        assert_eq!((kept.len(), next), (CAPACITY, CAPACITY as u64 + 5));
        assert_eq!((kept[0].seq, kept[0].tick), (5, 5));
        r.clear();
        r.record(7, &traced(28, &[], &[]));
        assert_eq!(r.since(0).0[0].seq, 0);
    }

    #[test]
    fn a_long_call_keeps_its_first_arguments() {
        let mut r = Ring::new();
        let args: Vec<Cell> = (0..12).map(Cell).collect();
        r.record(0, &traced(1, &[7; 12], &args));
        let (kept, _) = r.since(0);
        assert_eq!(kept[0].arguments().len(), ARGUMENTS);
        assert_eq!(kept[0].arguments()[7], (7, 7));
    }
}
