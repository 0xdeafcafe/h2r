//! Register arguments and results, `Sig`, `Entry` and `Port`: how a ported
//! function is named, called from outside the AI and listed
//! (docs/engine/sim-ai/ai-port-plan.md, "The skeleton").

use crate::cx::AiCx;

/// One row of a module's `PORTS`: the guest address and the Rust path of its port.
pub type Port = (u32, &'static str);

/// A guest register an argument arrives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    Eax,
    Ecx,
    Edx,
    Ebx,
    Esi,
    Edi,
    Ebp,
}

/// What a function returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetKind {
    /// Nothing the callers use.
    None,
    /// `al`, a `bool`.
    Al,
    /// `eax`: an integer or a `Handle`'s raw value.
    Eax,
    /// `st0` or `xmm0`, an `f32`.
    Float,
}

/// A function's calling convention as its prologue shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sig {
    /// The registers the arguments come in, in the order the Rust function takes them.
    pub regs: &'static [Reg],
    /// Stack arguments, lowest first.
    pub stack: u8,
    pub ret: RetKind,
}

impl Sig {
    pub const fn new(regs: &'static [Reg], stack: u8, ret: RetKind) -> Self {
        Self { regs, stack, ret }
    }
}

/// Where a call's pointer argument is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Reg(Reg),
    /// Stack argument `i`, lowest first.
    Stack(u8),
}

/// A block of words the callee reads and writes through a pointer: the host
/// puts the block in guest scratch, passes its address in `at`, runs the
/// callee and reads the block back into `words`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mem {
    pub at: Slot,
    /// The callee's words.
    pub words: Vec<u32>,
}

impl Mem {
    /// A block of `words`, passed in `at`.
    pub fn new(at: Slot, words: &[u32]) -> Self {
        Self { at, words: words.to_vec() }
    }
    /// A block of floats, passed in `at`.
    pub fn floats(at: Slot, v: &[f32]) -> Self {
        Self { at, words: v.iter().map(|f| f.to_bits()).collect() }
    }
    /// The first `N` words as floats.
    pub fn to_floats<const N: usize>(&self) -> [f32; N] {
        std::array::from_fn(|i| f32::from_bits(self.words[i]))
    }
}

/// The most stack words one call passes (`26ccb0` takes fourteen).
pub const STACK_WORDS: usize = 16;

/// The most pointer arguments one call passes (`11ea30` takes four, in `ecx`, `edx`, `esi`, `edi`).
pub const MEMS: usize = 4;

/// The arguments of one call as the guest passes them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    /// `eax`, `ecx`, `edx`, `ebx`, `esi`, `edi`, `ebp`.
    pub regs: [u32; 7],
    /// Stack arguments, lowest first.
    pub stack: [u32; STACK_WORDS],
    /// Pointer arguments, with the words each points at (in and out): at most [`MEMS`].
    pub mem: [Option<Mem>; MEMS],
    /// `xmm0`, as bits: the float a callee takes in the SSE unit.
    pub xmm0: u32,
    /// The callee reads and writes none of the [`crate::x::Stores`]: it reads the level's and the
    /// tags' data, or only its arguments ([`crate::x::call_level`]). The guest host then moves no
    /// store around it.
    pub storeless: bool,
}

impl Args {
    pub const fn none() -> Self {
        Self { regs: [0; 7], stack: [0; STACK_WORDS], mem: [const { None }; MEMS], xmm0: 0, storeless: false }
    }
    pub fn reg(&self, r: Reg) -> u32 {
        self.regs[r as usize]
    }
    pub fn eax(&self) -> u32 {
        self.regs[0]
    }
    pub fn ecx(&self) -> u32 {
        self.regs[1]
    }
    pub fn edx(&self) -> u32 {
        self.regs[2]
    }
    pub fn ebx(&self) -> u32 {
        self.regs[3]
    }
    pub fn esi(&self) -> u32 {
        self.regs[4]
    }
    pub fn edi(&self) -> u32 {
        self.regs[5]
    }
    pub fn ebp(&self) -> u32 {
        self.regs[6]
    }
    /// Stack argument `i`, lowest first.
    pub fn stack(&self, i: usize) -> u32 {
        self.stack[i]
    }
    /// Stack argument `i` as an `f32`.
    pub fn stack_f32(&self, i: usize) -> f32 {
        f32::from_bits(self.stack[i])
    }
    pub fn with_reg(mut self, r: Reg, v: u32) -> Self {
        self.regs[r as usize] = v;
        self
    }
    pub fn with_stack(mut self, i: usize, v: u32) -> Self {
        self.stack[i] = v;
        self
    }
    /// Adds a pointer argument: `words` at the first free block, passed in `at`.
    pub fn with_mem(mut self, at: Slot, words: &[u32]) -> Self {
        let free = self.mem.iter_mut().find(|m| m.is_none()).expect("a call passes at most MEMS pointers");
        *free = Some(Mem::new(at, words));
        self
    }
}

/// What one call returns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ret {
    pub eax: u32,
    pub float: f32,
}

impl Ret {
    pub const fn none() -> Self {
        Self { eax: 0, float: 0.0 }
    }
    pub const fn eax(v: u32) -> Self {
        Self { eax: v, float: 0.0 }
    }
    pub const fn al(v: bool) -> Self {
        Self { eax: v as u32, float: 0.0 }
    }
    pub const fn float(v: f32) -> Self {
        Self { eax: 0, float: v }
    }
}

/// The type of an entry's thunk: the typed function behind an erased call.
pub type Thunk =
    for<'a, 'b> fn(&'a mut AiCx<'b>, &'a Args) -> std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// A function called from outside the AI: its address, its `Sig` and the typed function.
#[derive(Clone, Copy)]
pub struct Entry {
    pub addr: u32,
    pub sig: Sig,
    pub call: Thunk,
    replaces: bool,
    tags_only: Option<TagsThunk>,
    no_tags: bool,
    game: GameReads,
}

/// What an entry's hook reads of the game before the call ([`Entry::game_reads`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameReads {
    /// The engine's globals and engine object, the game time and the stream's word; the stream written back.
    Full,
    /// The engine mode word `[[0x4e6948] + 8]` only, as retail's body reads it first: no engine object,
    /// no time, no stream.
    Mode,
    /// Nothing.
    None,
}

/// The body of an entry that reads the AI's tags and its arguments and nothing else: a hook may
/// call it without importing the AI, the objects or the players around the call.
pub type TagsThunk = fn(&crate::tags::AiTags, &Args) -> Ret;

impl Entry {
    pub const fn new(addr: u32, sig: Sig, call: Thunk) -> Self {
        Self { addr, sig, call, replaces: false, tags_only: None, no_tags: false, game: GameReads::Full }
    }
    /// Marks the entry as reading only the tags and its arguments: `body` gives what `call` gives,
    /// with no store.
    pub const fn reads_tags_only(mut self, body: TagsThunk) -> Self {
        self.tags_only = Some(body);
        self
    }
    /// The tags-only body, when the entry has one.
    pub const fn tags_only(&self) -> Option<TagsThunk> {
        self.tags_only
    }
    /// Marks the entry: no `gap!` is left under it, so the hook stays while
    /// lifted callers exist and the guest body leaves the lift.
    pub const fn replaces_guest(mut self) -> Self {
        self.replaces = true;
        self
    }
    pub const fn is_replaces_guest(&self) -> bool {
        self.replaces
    }
    /// Marks the entry as reading no tag: its hook reads none before the call, so the guest may call it
    /// while no map's tags are there to read (a player made or reset at a map's load).
    pub const fn reads_no_tags(mut self) -> Self {
        self.no_tags = true;
        self
    }
    /// Whether the entry's body reads the AI's tags.
    pub const fn reads_tags(&self) -> bool {
        !self.no_tags
    }
    /// Marks the entry as reading no game: its body reads neither `cx.game`, `cx.tick` nor `cx.rng`, so
    /// its hook reads none of the engine's globals, the game time or the stream's word before the call and
    /// writes no stream after, as retail's body reads none of them. The player slot walks run where no
    /// engine is set (`1c7fe0` at a map's load, `14b5ea`), so the engine table's word there is no object.
    pub const fn reads_no_game(mut self) -> Self {
        self.game = GameReads::None;
        self
    }
    /// Marks the entry as reading only the engine mode of the game (`cx.engine_mode()`), as retail's body
    /// reads `[[0x4e6948] + 8]` and nothing else of it: its hook reads no engine object, time or stream.
    pub const fn reads_only_engine_mode(mut self) -> Self {
        self.game = GameReads::Mode;
        self
    }
    /// What the entry's hook reads of the game.
    pub const fn game_reads(&self) -> GameReads {
        self.game
    }
}
