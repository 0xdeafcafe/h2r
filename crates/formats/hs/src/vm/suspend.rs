//! Parking a pass at an engine call and finishing it later
//! (docs/formats/hs/hs_vm.md, "Guest adapter"). An [`Engine::call`] that
//! returns [`EngineError::Pending`] leaves its frame on the thread with
//! every argument evaluated; the pass (an update or a map initialization)
//! stops there, and [`Vm::resume`] completes that same dispatch with the
//! engine's answer and carries on. Nothing is counted twice: the
//! dispatch, the builtin and the thread execution were counted when the
//! call was first made.
use super::{Cell, Datum, Engine, EngineError, HsType, Schedule, Vm, VmError, VmResult};

/// The engine call a parked pass waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCall {
    pub index: u16,
    /// The descriptor's guest evaluate address.
    pub evaluate: u32,
    /// The call node; its type `+4` is [`Self::node_type`].
    pub expr: Datum,
    /// The calling thread's slot and salt.
    pub thread: u16,
    pub salt: u16,
    pub return_type: HsType,
    pub node_type: HsType,
    pub parameters: Vec<u16>,
    pub arguments: Vec<Cell>,
}

/// What finishes a [`PendingCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The value at the builtin's declared return type; the VM casts it
    /// to the node's type, as `0x00209ae0` does.
    Returned(Cell),
    /// The value already cast to the node's type (a guest evaluator ran
    /// its own `0x00209ae0`); the VM stores it as it is.
    AtNodeType(Cell),
    /// The call failed; the thread faults as a synchronous failure would.
    Failed(EngineError),
}

/// How far a pass got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Done,
    /// Parked at [`Vm::pending`]; call [`Vm::resume`].
    Pending,
}

/// How [`Vm::start_evaluation`] began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// An atom: its value, no thread kept.
    Value(Cell),
    /// A call, on the thread in `slot`.
    Running { slot: usize, pass: Pass },
}

/// Where a parked pass carries on.
#[derive(Debug, Clone, Copy)]
pub(super) enum Resume {
    Update(Schedule),
    Init { global: usize, thread: usize },
    /// One thread run on its own (a command thread, an evaluation).
    Thread,
}

/// A parked pass set aside while its guest evaluator re-enters the VM.
#[derive(Debug, Clone)]
pub(super) struct Aside {
    pending: Option<PendingCall>,
    resume_at: Option<Resume>,
    current: Option<usize>,
    frame: usize,
}

impl Vm<'_> {
    /// The call a parked pass waits on.
    pub fn pending(&self) -> Option<&PendingCall> {
        self.pending.as_ref()
    }

    /// Set the parked pass aside before a VM entry its guest evaluator
    /// makes: a builtin body that creates a command-script thread
    /// (`0x00209520`) or evaluates an expression (`0x00209490`) runs a
    /// pass of its own inside the parked call, as retail runs it inside
    /// the caller's dispatch. That pass parks and resumes on its own;
    /// [`Self::take_back`] puts the outer one back. With nothing parked
    /// this sets aside nothing.
    pub fn set_aside(&mut self) {
        self.aside.push(Aside {
            pending: self.pending.take(),
            resume_at: self.resume_at.take(),
            current: self.current,
            frame: self.frame,
        });
    }

    /// Put back the pass [`Self::set_aside`] set aside last.
    pub fn take_back(&mut self) {
        let Some(a) = self.aside.pop() else { return };
        self.pending = a.pending;
        self.resume_at = a.resume_at;
        self.current = a.current;
        self.frame = a.frame;
    }

    /// The threads whose guest evaluator is still running under a
    /// re-entrant VM entry: their guest records hold the evaluator's
    /// frames until it returns.
    pub fn calls_in_flight(&self) -> impl Iterator<Item = u16> + '_ {
        self.aside.iter().filter_map(|a| a.pending.as_ref()).map(|p| p.thread)
    }

    /// Finish the parked call with `answer` and carry the pass on. It may
    /// park again at a later call.
    pub fn resume(&mut self, e: &mut dyn Engine, answer: Answer) -> VmResult<Pass> {
        let (Some(call), Some(at)) = (self.pending.take(), self.resume_at.take()) else {
            return Err(VmError::Node("resume without a pending call".into()));
        };
        self.answer = Some((call.index, answer));
        let t = call.thread as usize;
        match at {
            Resume::Update(schedule) => {
                self.run_from(e, t, true);
                if self.pending.is_some() {
                    self.resume_at = Some(Resume::Update(schedule));
                    return Ok(Pass::Pending);
                }
                Ok(self.pass(e, schedule))
            }
            Resume::Thread => {
                self.run_from(e, t, true);
                if self.pending.is_some() {
                    self.resume_at = Some(Resume::Thread);
                    return Ok(Pass::Pending);
                }
                Ok(Pass::Done)
            }
            Resume::Init { global, thread } => {
                let r = self
                    .execute(e, thread, true)
                    .and_then(|()| self.global_executed(e, thread, global))
                    .and_then(|()| self.write_back(e, global as u16));
                match r {
                    Err(VmError::Parked) => {
                        self.resume_at = Some(Resume::Init { global, thread });
                        return Ok(Pass::Pending);
                    }
                    Err(error) => self.initializer_fault(thread, error),
                    Ok(()) => {}
                }
                self.globals_from(e, thread, global + 1)
            }
        }
    }

    /// Complete the parked dispatch on thread `t` (the top frame is the
    /// call): the rest of `0x00209ae0`.
    pub(super) fn complete_pending(&mut self, e: &mut dyn Engine, t: usize) -> VmResult<()> {
        let (index, answer) = self
            .answer
            .take()
            .ok_or_else(|| VmError::Node("resumed thread without an answer".into()))?;
        match answer {
            Answer::Returned(v) => {
                e.traced_result(t as u16, index, v);
                self.ret(e, t, v)
            }
            Answer::AtNodeType(v) => {
                e.traced_result(t as u16, index, v);
                self.ret_uncast(t, v);
                self.apply_wake(e, t);
                Ok(())
            }
            Answer::Failed(error) => Err(VmError::Engine { index, error }),
        }
    }
}
