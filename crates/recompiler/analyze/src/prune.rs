//! Which guest functions a lift can leave out once Rust replaces some
//! entries (`docs/recompiler/emit/lift-pruning.md`, "Reachability").
//!
//! Nodes are owners. An edge to a replaced function's entry stops there
//! (the cut); an edge to one of its interior entries keeps the whole owner.
//! Every function discovery found by anything but a direct call or tail
//! call is a root, and so is every function entry stored anywhere: an
//! immediate in code or an aligned word in a data section (not a switch's
//! jump table slot, and not a word that lands inside a function). A function is
//! dropped only when no root reaches it without passing a cut.
//!
//! [`Graph::build`] reads the analyzer's CFGs once; [`keep_in`] walks a
//! graph, so tests can hand it an invented one. The walk is breadth-first
//! and records how it first reached each kept function ([`Why`]), so
//! [`Keep::path`] answers "why is this kept" with a shortest chain back to
//! a root. All inputs are sorted maps
//! and sets: the result and its digest do not depend on hash order.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

use iced_x86::{Instruction, OpKind, Register};
use xbe::Xbe;

pub mod gaps;

use crate::cfg::{CallTarget, CfgBuilder};
use crate::{Analysis, Source, is_code_section};

/// One function in the reachability graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub source: Source,
    /// Static addresses control leaves for: direct call targets, tail
    /// transfers, and branches or switch cases that land on another entry.
    pub targets: BTreeSet<u32>,
    /// Code addresses the function's own instructions hold (immediates and
    /// displacements): a root only while the function is kept.
    pub refs: BTreeSet<u32>,
    /// Addresses the function's instructions hold that are the location of
    /// a stored code word ([`Graph::stored_at`]): the function names a
    /// table of code pointers (a vtable, a handler table). [`keep_libraries`]
    /// uses it to tell a library's own vtables from shared tables.
    pub data_refs: BTreeSet<u32>,
    /// Addresses the function's instructions hold that lie in a data
    /// section, whatever sits there: [`keep_libraries`] uses it to tell a
    /// library's own data section from one other code reads.
    pub data_addrs: BTreeSet<u32>,
    /// Bytes of code in the function's CFG.
    pub bytes: u32,
}

/// The graph [`keep_in`] walks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Graph {
    /// Every discovered function, by entry.
    pub functions: BTreeMap<u32, Node>,
    /// Addresses inside a function that something can enter by: CFG
    /// interior entries, and stored values landing on an instruction start.
    /// Value: the owner.
    pub interior: BTreeMap<u32, u32>,
    /// The CFG interior entries among `interior`: addresses control really
    /// jumps to (a jump target, a switch case). The rest of `interior` is an
    /// instruction start a data word or immediate happens to equal.
    pub jump_targets: BTreeSet<u32>,
    /// Function entries stored in data: aligned words in data sections
    /// (vtables, callback and handler tables), less the slots of switch
    /// jump tables. Always roots. A word that lands inside a function
    /// rather than on its entry is not here. The addresses held by code are
    /// [`Node::refs`].
    pub stored: BTreeSet<u32>,
    /// The words behind `stored`: location in a data section, to the code
    /// address it holds.
    pub stored_at: BTreeMap<u32, u32>,
    /// Aligned data words that hold the location of a `stored_at` word: a
    /// pointer to a table of code pointers, held by data (a static object's
    /// vtable pointer).
    pub data_pointed: BTreeSet<u32>,
    /// `[start, end)` of each data (non-code) section.
    pub data_ranges: Vec<(u32, u32)>,
    /// Aligned words outside the metadata sections that hold the location of
    /// a [`Self::stored_at`] word, as (location, value): who points at a
    /// table slot, so whether a library's own data section is shared.
    pub data_pointers: Vec<(u32, u32)>,
    /// Aligned words outside the metadata sections that hold an address in a
    /// data section, by location: the pointer arrays that lead to tables of
    /// code pointers (an object type's definitions), for `h2 graph`'s second
    /// table hop (`tables::pointer_taken`).
    pub data_words: BTreeMap<u32, u32>,
    /// Stored code addresses found only in [`METADATA_SECTIONS`]: blobs and
    /// build tables, never code-pointer tables.
    pub blob_only: BTreeSet<u32>,
    /// Locations of metadata words that also resemble code pointers. A
    /// value can appear both here and in a library's private vtable.
    pub blob_words: BTreeSet<u32>,
    /// Stored addresses whose only words are coincidences in the audited
    /// image's DOLBY section ([`Graph::dolby_only_roots`]): their stored
    /// word is no root. Empty for every other image.
    pub dolby_only: BTreeSet<u32>,
    /// The counter of the base-displacement rule ([`BASE_DISP_RULE`]): by
    /// function, the displacements it did not read as held code addresses,
    /// where each lands on a function entry or an instruction start and no
    /// other operand of the function holds the same value. Empty when the
    /// rule is off.
    pub base_disp_dropped: BTreeMap<u32, BTreeSet<u32>>,
}

/// Data sections that hold no code pointers: the Dolby encoder's tables, the
/// DSP images, the title and save images, and the XDK's library-ID table
/// (which only the debugger reads). A word there that equals a code address
/// is a coincidence of the data or a build record, not a vtable.
pub const METADATA_SECTIONS: &[&str] = &["DOLBY", "DSPImage", "$$XTIMAGE", "$$XSIMAGE", ".XTLID"];

/// FNV-1a of the retail image audited for DOLBY words and immediate operands.
const AUDITED_RETAIL_IMAGE: u64 = 0x9c29_1757_4228_0993;

fn audited_retail_image(image: &[u8]) -> bool {
    let mut hash = Fnv::default();
    hash.bytes(image);
    hash.0 == AUDITED_RETAIL_IMAGE
}

/// Why a function is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dropped {
    /// Replaced entries whose cut bodies reach this function through
    /// dropped code only. A replaced function's own body lists itself.
    /// Empty if nothing reaches it at all.
    pub by: BTreeSet<u32>,
    pub bytes: u32,
}

/// How the walk first reached a kept function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// A root: found by something other than a direct call or tail call
    /// (`Entry`, `CodeRef`, `DataPointer`, `GapScan`, ...).
    Found(Source),
    /// A root: a code address stored in a data section (an aligned word:
    /// vtables, callback and handler tables). `at` is the stored value, an
    /// interior entry when it is not the owner's.
    Stored { at: u32 },
    /// A root the caller gave ([`keep`]'s `extra_roots`). `at` as above.
    Extra { at: u32 },
    /// An exiting edge of the kept function `caller`: a direct call, tail
    /// transfer, or branch or switch case landing on another entry. `at` is
    /// the edge's target, an interior entry when it is not the owner's.
    From { caller: u32, at: u32 },
    /// An address the kept function `caller` holds in an immediate or
    /// displacement ([`Node::refs`]). `at` as in `From`.
    Held { caller: u32, at: u32 },
}

impl Why {
    /// Whether this is a root rather than an edge.
    pub fn is_root(self) -> bool {
        !matches!(self, Why::From { .. } | Why::Held { .. })
    }
}

/// The result of [`keep`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keep {
    pub kept: BTreeSet<u32>,
    /// How the walk first reached each kept owner; its keys are `kept`.
    pub why: BTreeMap<u32, Why>,
    pub dropped: BTreeMap<u32, Dropped>,
    /// FNV-1a over the replaced entries and the dropped set, in order.
    pub digest: u64,
}

impl Keep {
    /// Why `owner` is kept: its own step first, then each caller's, ending
    /// at a root. A shortest such chain (the walk is breadth-first). `None`
    /// when `owner` is not a kept owner (dropped, unknown, or an interior
    /// address: map it through [`Graph::interior`] first).
    pub fn path(&self, owner: u32) -> Option<Vec<(u32, Why)>> {
        let mut out = Vec::new();
        let mut cur = owner;
        loop {
            let why = *self.why.get(&cur)?;
            out.push((cur, why));
            match why {
                Why::From { caller, .. } | Why::Held { caller, .. } => cur = caller,
                _ => return Some(out),
            }
        }
    }
}

/// Whether `insn`'s memory operand is a displacement off a base register
/// with no index register (`[reg+disp32]`, `lea r,[reg+disp32]`, from a
/// ModRM with mod 01 or 10 and no SIB index). Such a displacement is a
/// structure offset: a code address reaches code as an immediate, as an
/// absolute `[disp32]` or through an indexed table `[idx*4+table]`, and the
/// data words of a table are roots of their own (`Graph::stored`). Retail:
/// eleven instructions of the actor-record code held offsets that equal
/// instruction starts inside the present `0x13f10`.
/// The XBE section [`BASE_DISP_RULE`] applies to: the game's own code.
pub const OWN_CODE_SECTION: &str = ".text";

pub const BASE_DISP_RULE: &str = "in the game's own .text, a base-register displacement with no index is not a held code address";

fn base_only_memory(insn: &Instruction) -> bool {
    insn.memory_base() != Register::None && insn.memory_index() == Register::None
}

/// The operands of `insn` that can hold a code address, as `(value,
/// base_disp)`: immediates and displacements. `base_disp` marks a
/// displacement the [`BASE_DISP_RULE`] reads as a number.
fn operands(insn: &Instruction) -> Vec<(u32, bool)> {
    let mut out = Vec::new();
    for i in 0..insn.op_count() {
        match insn.op_kind(i) {
            OpKind::Memory => out.push((insn.memory_displacement32(), base_only_memory(insn))),
            OpKind::Immediate32 => out.push((insn.immediate32(), false)),
            _ => {}
        }
    }
    out
}

/// Immediates that equal a code address by coincidence, as (instruction
/// address, operand value): the graph does not read them as a held code
/// address ([`Node::refs`]). Each is one instruction proved a number.
/// Displacements off a base register are covered by [`BASE_DISP_RULE`].
///
/// | Instruction | Bytes | In |
/// |---|---|---|
/// | `0x001f8ef5` `add eax, 0x140d4` | `05 d4 40 01 00` | `0x1f8a70`: a field's address, after a null test |
/// | `0x001cec3a` `push 0x1409b` | `68 9b 40 01 00` | `0x1cec30`: the size argument of the allocator's virtual `allocate` (`call [eax]`, slot 0 of the vtable at `0x453308` is `0x11ca20`, which pushes the argument as the allocation size) |
/// | `0x0001609d` `mov [eax], 0x101a60` | `c7 00 60 1a 10 00` | vertex attribute 6, four words |
/// | `0x0004ea7b`, `0x0022560a` `mov [eax], 0x101ad0` | `c7 00 d0 1a 10 00` | vertex attribute 13, four words |
/// | `0x00402086` `mov [ebx+0x7f4], 0x28c3ff` | `c7 83 f4 07 00 00 ff c3 28 00` | `0x40203c` copies this word to GPU register `+0x400880` at `0x4020d4` |
/// | `0x00053593`, `0x00053f51`, `0x00182267`, `0x00182936`, `0x00183974`, `0x001c5320`, `0x001d4902`, `0x001d512f` `push 0x8001f` | `68 1f 00 08 00` | the exception mask argument of `_controlfp` (`call 0x3212d6`) |
/// | `0x0032119b`, `0x003212bf` `or eax`; `0x00321226` `test ebx` | | the CRT's abstract denormal bit in the control and status words |
/// | `0x0001956e`, `0x0008267c`, `0x00082833`, `0x000ed8f0`, `0x0011a61b`, `0x00168a54`, `0x0016b502`, `0x00187bd3`, `0x001d6728`, `0x00220ce5`, `0x00220ceb`, `0x0033b9f4`, `0x0033db61`, `0x00409ddd` | | bit 19 of a flags word |
/// | `0x00327fb0` `test eax` | `a9 00 00 08 00` | the quiet bit of a double's high half |
/// | `0x0001d9c1`, `0x0001d9ee`, `0x00086329`, `0x00086484`, `0x00086496`, `0x003f524e` | | a 512 KiB offset or size |
/// | `0x003f5311`, `0x003f5bd3`, `0x003f88d2`, `0x003f8937`, `0x003fa59f`, `0x003ffa45`, `0x004000f8`, `0x0040015c`, `0x004001c5` | | NV2A push buffer headers: two words to one method |
/// | `0x003f78af`, `0x003f78b5`, `0x003f7933`, `0x003f7939`, `0x003f83bf`, `0x003f851e`, `0x003fb5aa` | | one internal reference in a D3D resource's common word |
/// | `0x003f7747` `mov [0x480064], 0x80004` | | the vertex format bits of the device capabilities |
/// | `0x00402bed`, `0x00402c5e` `mov esi` | | words of the graphics context image |
/// | `0x004092b7` `or eax` | `0d 00 00 08 00` | a USB endpoint descriptor's packet size, 8 |
/// | `0x0001dbff` `cmp eax` | `3d a0 86 01 00` | render target teardown stops after 100,000 retries |
/// | `0x0001e11b` `push` | `68 00 c0 01 00` | transparent geometry buffer size at allocation `0x3312cc` |
/// | `0x0012b411` `mov ecx` | `b9 00 10 06 00` | lower physical arena boundary, passed to `0x2d156a` |
/// | `0x0032993a` `cmp eax` | `3d 00 80 01 00` | rounding comparison after masking the low 17 bits |
/// | `0x00403565` `or eax` | `0d 00 80 01 00` | combiner control bits |
/// | `0x000bbf67` `or ecx` | `81 c9 00 00 08 00` | set object flag bit 19 |
/// | `0x001d246f` `test eax` | `a9 00 00 08 00` | check bit 19 before checking bit 20 |
pub const NOT_CODE_REFS: &[(u32, u32)] = &[
    (0x002d_6eef, 0x0009_0020), // push FSCTL_DISMOUNT_VOLUME
    (0x001a_4759, 0x0006_0000), // mov ecx, UI allocation size
    (0x003f_b56d, 0x0006_0000), // cmp esi, D3D resource type
    (0x001f_8ef5, 0x0001_40d4),
    (0x001c_ec3a, 0x0001_409b),
    (0x0001_609d, 0x0010_1a60),
    (0x0004_ea7b, 0x0010_1ad0),
    (0x0022_560a, 0x0010_1ad0),
    (0x0040_2086, 0x0028_c3ff),
    (0x0001_956e, 0x0008_0000),
    (0x0001_d9c1, 0x0008_0000),
    (0x0001_d9ee, 0x0008_0000),
    (0x0005_3593, 0x0008_001f),
    (0x0005_3f51, 0x0008_001f),
    (0x0008_267c, 0x0008_0000),
    (0x0008_2833, 0x0008_0000),
    (0x0008_6329, 0x0008_0000),
    (0x0008_6484, 0x0008_0000),
    (0x0008_6496, 0x0008_0000),
    (0x000e_d8f0, 0x0008_0000),
    (0x0011_a61b, 0x0008_0000),
    (0x0016_8a54, 0x0008_0000),
    (0x0016_b502, 0x0008_0000),
    (0x0018_2267, 0x0008_001f),
    (0x0018_2936, 0x0008_001f),
    (0x0018_3974, 0x0008_001f),
    (0x0018_7bd3, 0x0008_0000),
    (0x001c_5320, 0x0008_001f),
    (0x001d_4902, 0x0008_001f),
    (0x001d_512f, 0x0008_001f),
    (0x001d_6728, 0x0008_0000),
    (0x0022_0ce5, 0x0008_0000),
    (0x0022_0ceb, 0x0008_0000),
    (0x0032_119b, 0x0008_0000),
    (0x0032_1226, 0x0008_0000),
    (0x0032_12bf, 0x0008_0000),
    (0x0032_7fb0, 0x0008_0000),
    (0x0033_b9f4, 0x0008_0000),
    (0x0033_db61, 0x0008_0000),
    (0x003f_524e, 0x0008_0000),
    (0x003f_5311, 0x0008_0320),
    (0x003f_5bd3, 0x0008_038c),
    (0x003f_7747, 0x0008_0004),
    (0x003f_78af, 0x0008_0000),
    (0x003f_78b5, 0x0008_0000),
    (0x003f_7933, 0x0008_0000),
    (0x003f_7939, 0x0008_0000),
    (0x003f_83bf, 0x0008_0000),
    (0x003f_851e, 0x0008_0000),
    (0x003f_88d2, 0x0008_0200),
    (0x003f_8937, 0x0008_0200),
    (0x003f_a59f, 0x0008_0288),
    (0x003f_b5aa, 0x0008_0000),
    (0x003f_fa45, 0x0008_0318),
    (0x0040_00f8, 0x0008_02a0),
    (0x0040_015c, 0x0008_0288),
    (0x0040_01c5, 0x0008_0288),
    (0x0040_2bed, 0x0008_0000),
    (0x0040_2c5e, 0x0008_0008),
    (0x0040_92b7, 0x0008_0000),
    (0x0040_9ddd, 0x0008_0000),
    (0x000b_bf67, 0x0008_0000),
    (0x001d_246f, 0x0008_0000),
    (0x0001_dbff, 0x0001_86a0),
    (0x0001_e11b, 0x0001_c000),
    (0x0012_b411, 0x0006_1000),
    (0x0032_993a, 0x0001_8000),
    (0x0040_3565, 0x0001_8000),
];

// Only the audited image has these tables. Match the slot and the value:
// several of the values also occur as real entry points elsewhere.
fn numeric_word(section: &str, at: u32, value: u32) -> bool {
    match section {
        ".XTLID" => true, // XDK library identifiers and symbol addresses
        ".rdata" => matches!(
            (at, value),
            (0x0043_5690, 0x0025_0020) // packed interval endpoints
                | (0x0044_ff4c, 0x0007_0060) // packed flags
                | (0x0043_dcc4, 0x0032_42e8)
                | (0x0043_c4c8, 0x0007_65c0)
                | (0x0043_db18, 0x000a_fa40)
                | (0x0043_c6c8, 0x000b_18a0)
                | (0x0043_c880 | 0x0043_c890 | 0x0043_d730 | 0x0043_d8a0 | 0x0043_f484, 0x0006_0000)
        ),
        "XON_RD" => (at, value) == (0x0056_baf8, 0x0006_0000),
        _ => false,
    }
}

impl Graph {
    /// The [`Self::blob_only`] values whose every stored word lies in
    /// `[start, end)` and is named by no code or data outside the DSP blob.
    /// A value some function's code holds is left alone.
    fn dolby_only_roots(&self, start: u32, end: u32, external: &BTreeSet<u32>) -> BTreeSet<u32> {
        let mut locations: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (&at, &value) in &self.stored_at {
            if self.blob_only.contains(&value) {
                locations.entry(value).or_default().push(at);
            }
        }
        let named: BTreeSet<u32> = self.functions.values().flat_map(|n| n.data_refs.iter().copied()).collect();
        locations.retain(|value, at| {
            at.iter().all(|a| (start..end).contains(a) && !named.contains(a) && !external.contains(a))
                && !self.functions.values().any(|n| n.refs.contains(value))
        });
        locations.into_keys().collect()
    }

    /// The graph of every function `analysis` found in `xbe`, less
    /// displacements covered by [`BASE_DISP_RULE`] and, on the audited
    /// retail image, the immediate operands in [`NOT_CODE_REFS`].
    pub fn build(xbe: &Xbe, analysis: &Analysis) -> Self {
        let audited = audited_retail_image(xbe.data());
        let numbers = if audited { NOT_CODE_REFS } else { &[] };
        Self::build_graph(xbe, analysis, numbers, true, audited)
    }

    /// [`Graph::build`] that reads each operand in `not_code` (instruction
    /// address, value) as a number, not a held code address, and applies
    /// [`BASE_DISP_RULE`] only when `base_disp` is set.
    pub fn build_with(xbe: &Xbe, analysis: &Analysis, not_code: &[(u32, u32)], base_disp: bool) -> Self {
        Self::build_graph(xbe, analysis, not_code, base_disp, audited_retail_image(xbe.data()))
    }

    fn build_graph(
        xbe: &Xbe,
        analysis: &Analysis,
        not_code: &[(u32, u32)],
        base_disp: bool,
        audited: bool,
    ) -> Self {
        let builder = CfgBuilder::new(analysis, xbe);
        let mut g = Graph {
            data_ranges: xbe.sections.iter().filter(|s| !is_code_section(s)).map(|s| (s.va, s.va.wrapping_add(s.vsize))).collect(),
            ..Graph::default()
        };
        // The rule reads the game's own code only: the sections named
        // `.text`. The statically linked libraries (D3D, DSOUND, XPP, ...)
        // are hand-written or link-time-generated code, where a base plus a
        // displacement that is a code address may be a real pointer.
        let own_code: Vec<(u32, u32)> = xbe
            .sections
            .iter()
            .filter(|s| is_code_section(s) && s.name == OWN_CODE_SECTION)
            .map(|s| (s.va, s.va.wrapping_add(s.vsize)))
            .collect();
        let in_own_code = |pc: u32| own_code.iter().any(|&(a, b)| (a..b).contains(&pc));
        let mut base_disps: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for (&entry, f) in &analysis.functions {
            let mut node = Node { source: f.source, targets: BTreeSet::new(), refs: BTreeSet::new(), data_refs: BTreeSet::new(), data_addrs: BTreeSet::new(), bytes: 0 };
            let mut disp: BTreeSet<u32> = BTreeSet::new();
            let Some(cfg) = builder.build(entry) else {
                g.functions.insert(entry, node);
                continue;
            };
            for block in cfg.blocks.values() {
                node.bytes += block.end - block.start;
                node.targets.extend(block.edges.iter().filter(|e| e.exits).filter_map(|e| e.target));
                for &pc in &block.insns {
                    if let Some(insn) = builder.code().decode(pc) {
                        for (v, is_disp) in operands(&insn).into_iter().filter(|&(v, _)| !not_code.contains(&(pc, v))) {
                            if is_disp && base_disp && in_own_code(pc) {
                                disp.insert(v);
                            } else {
                                node.refs.insert(v);
                            }
                        }
                    }
                }
            }
            node.targets.extend(cfg.calls.iter().filter_map(|c| match c.target {
                CallTarget::Direct(t) => Some(t),
                _ => None,
            }));
            for &i in &cfg.interior_entries {
                g.interior.insert(i, entry);
                g.jump_targets.insert(i);
            }
            if !disp.is_empty() {
                base_disps.insert(entry, disp);
            }
            g.functions.insert(entry, node);
        }
        // The words a `jmp [table + index * 4]` reads are not stored code
        // pointers: the switch's own function reads them, and its CFG
        // already has an edge for each case.
        let mut slots = jump_table_slots(analysis);
        for s in xbe.sections.iter().filter(|s| !is_code_section(s)) {
            if let Ok(bytes) = xbe.section_bytes(s) {
                for (i, w) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let at = s.va.wrapping_add(4 * i as u32);
                    let value = u32::from_le_bytes(*w);
                    if audited && numeric_word(&s.name, at, value) {
                        slots.insert(at);
                    } else if !slots.contains(&at) {
                        g.stored.insert(value);
                    }
                }
            }
        }
        // Keep only values that land on code, mapping instruction starts
        // inside a function to their owner. Only a value that is a function
        // entry stays in `stored`: a word that lands strictly inside a
        // function is a case label, a handler of its own try block or a
        // number that equals an instruction start, and none of those enters
        // the function from outside. (Retail: a table of random numbers in
        // `.rdata` and the Dolby tables land inside 140 render functions.)
        let lands = |g: &mut Graph, v: u32| {
            // The held-address pass temporarily takes g.functions out of the
            // graph. An exact entry is still an entry during that pass.
            if analysis.functions.contains_key(&v) || g.interior.contains_key(&v) {
                true
            } else if let Some(('I', Some(owner))) = analysis.claim(v) {
                g.interior.insert(v, owner);
                true
            } else {
                false
            }
        };
        let stored = std::mem::take(&mut g.stored);
        for v in stored {
            if lands(&mut g, v) && g.functions.contains_key(&v) {
                g.stored.insert(v);
            }
        }
        // The words behind `stored`, and the data words that point at one.
        for s in xbe.sections.iter().filter(|s| !is_code_section(s)) {
            if let Ok(bytes) = xbe.section_bytes(s) {
                for (i, w) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let v = u32::from_le_bytes(*w);
                    let at = s.va.wrapping_add(4 * i as u32);
                    if g.stored.contains(&v) && !slots.contains(&at) {
                        g.stored_at.insert(at, v);
                    }
                }
            }
        }
        // A DSP word can numerically address another word in the same blob.
        // Keep all such references for ordinary table analysis. Only the
        // image-gated DSP audit distinguishes pointers from other sections.
        let mut external = BTreeSet::new();
        for s in xbe.sections.iter().filter(|s| !is_code_section(s)) {
            if let Ok(bytes) = xbe.section_bytes(s) {
                for w in bytes.as_chunks::<4>().0 {
                    let v = u32::from_le_bytes(*w);
                    if g.stored_at.contains_key(&v) {
                        g.data_pointed.insert(v);
                        if s.name != "DOLBY" {
                            external.insert(v);
                        }
                    }
                }
            }
        }
        // Stored values found only in metadata sections, and the data words
        // that point into a data section.
        let data_ranges = g.data_ranges.clone();
        let in_data = |v: u32| data_ranges.iter().any(|&(a, b)| (a..b).contains(&v));
        let mut in_blob: BTreeSet<u32> = BTreeSet::new();
        let mut in_other: BTreeSet<u32> = BTreeSet::new();
        for s in xbe.sections.iter().filter(|s| !is_code_section(s)) {
            if let Ok(bytes) = xbe.section_bytes(s) {
                let blob = METADATA_SECTIONS.contains(&s.name.as_str());
                for (i, w) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let v = u32::from_le_bytes(*w);
                    let at = s.va.wrapping_add(4 * i as u32);
                    if g.stored.contains(&v) && !(audited && numeric_word(&s.name, at, v)) {
                        if blob {
                            in_blob.insert(v);
                            g.blob_words.insert(s.va.wrapping_add(4 * i as u32));
                        } else {
                            in_other.insert(v);
                        }
                    }
                    if !blob && g.stored_at.contains_key(&v) {
                        g.data_pointers.push((s.va.wrapping_add(4 * i as u32), v));
                    }
                    if !blob && in_data(v) {
                        g.data_words.insert(s.va.wrapping_add(4 * i as u32), v);
                    }
                }
            }
        }
        g.blob_only = in_blob.difference(&in_other).copied().collect();
        let mut functions = std::mem::take(&mut g.functions);
        let mut dropped: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for (&owner, node) in &mut functions {
            let refs = std::mem::take(&mut node.refs);
            // The data views read every operand, the rule or not: a table a
            // library names by a base displacement is still its table.
            let disp = base_disps.get(&owner);
            let every: BTreeSet<u32> = refs.iter().chain(disp.into_iter().flatten()).copied().collect();
            node.data_addrs = every.iter().copied().filter(|&v| in_data(v)).collect();
            node.data_refs = every.iter().copied().filter(|v| g.stored_at.contains_key(v)).collect();
            if let Some(disp) = disp {
                let lost: BTreeSet<u32> = disp
                    .iter()
                    .copied()
                    .filter(|v| !refs.contains(v))
                    .filter(|&v| {
                        g.interior.contains_key(&v) || matches!(analysis.claim(v), Some(('I', Some(_)))) || analysis.functions.contains_key(&v)
                    })
                    .collect();
                if !lost.is_empty() {
                    dropped.insert(owner, lost);
                }
            }
            node.refs = refs.into_iter().filter(|&v| lands(&mut g, v)).collect();
        }
        g.base_disp_dropped = dropped;
        g.functions = functions;
        // Reads every function's data and held addresses, so it runs last.
        if audited && let Some(s) = xbe.sections.iter().find(|s| s.name == "DOLBY")
        {
            g.dolby_only = g.dolby_only_roots(s.va, s.va.wrapping_add(s.raw_size), &external);
        }
        g
    }
}

/// The address of every word a switch's `jmp [table + index * 4]` can read,
/// holes included.
fn jump_table_slots(analysis: &Analysis) -> BTreeSet<u32> {
    analysis
        .jump_tables
        .values()
        .flat_map(|jt| (0..jt.count).map(move |i| jt.table.wrapping_add(4 * i)))
        .collect()
}

/// The functions a lift keeps when `replaced` entries are implemented in
/// Rust. `extra_roots` are addresses the plan needs whatever the guest
/// does: unreplaced chain points, guest functions Rust calls, hook resume
/// sites.
pub fn keep(xbe: &Xbe, analysis: &Analysis, replaced: &BTreeSet<u32>, extra_roots: &BTreeSet<u32>) -> Keep {
    keep_in(&Graph::build(xbe, analysis), replaced, extra_roots)
}

/// [`keep`] over a built graph.
pub fn keep_in(graph: &Graph, replaced: &BTreeSet<u32>, extra_roots: &BTreeSet<u32>) -> Keep {
    keep_cold(graph, replaced, extra_roots, &[])
}

/// [`keep_in`] with `cold` address ranges, `[start, end)`: code the image
/// holds but nothing live is known to run (the guest D3D library, whose
/// device the native renderer never makes). A data word, gap-scan find or
/// pointer-found function in a cold range is no root; a call, branch or
/// held address in a kept function still reaches in and keeps what it
/// names. What is left of a cold range is dropped with no owner.
pub fn keep_cold(graph: &Graph, replaced: &BTreeSet<u32>, extra_roots: &BTreeSet<u32>, cold: &[(u32, u32)]) -> Keep {
    walk(graph, replaced, extra_roots, cold, &[])
}

/// The walk behind [`keep_cold`] and [`keep_libraries`]. `cut` ranges are
/// cold ranges whose own vtables are no roots either: a stored word whose
/// value lies in a cut library, and that only functions of that library name
/// ([`Node::data_refs`]), is reached when one of them is kept instead.
/// A stored word in a private data section ([`Library::data`]) that lands in the library
/// is the library's own whatever its table's gaps, unless code outside the
/// library names the section or data outside it points in.
fn walk(
    graph: &Graph,
    replaced: &BTreeSet<u32>,
    extra_roots: &BTreeSet<u32>,
    cold: &[(u32, u32)],
    cut: &[&Library],
) -> Keep {
    // A vtable can span several sections of the same library.
    let in_cut = |va: u32| cut.iter().position(|lib| lib.contains(va));
    let in_cold = |va: u32| cold.iter().any(|&(s, e)| (s..e).contains(&va));
    let is_cold = |va: u32| in_cut(va).is_some() || in_cold(va);
    // The words in cut libraries only their own library's code names, by
    // location; and the values every word of which is such.
    let mut own_words: BTreeSet<u32> = BTreeSet::new();
    let mut own_values: BTreeSet<u32> = BTreeSet::new();
    if !cut.is_empty() {
        // Holders of a word: the functions naming a table (or a data word
        // pointing at one) from which the word is reached by consecutive
        // words. `u32::MAX` stands for data.
        let mut holders: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        let mut mark = |start: u32, holder: u32| {
            let mut w = start;
            while graph.stored_at.contains_key(&w) {
                holders.entry(w).or_default().insert(holder);
                w = w.wrapping_add(4);
            }
        };
        for (&f, n) in &graph.functions {
            for &d in &n.data_refs {
                mark(d, f);
            }
        }
        for &p in &graph.data_pointed {
            mark(p, u32::MAX);
        }
        // The words of the libraries' own data sections.
        let mut data_own: BTreeSet<u32> = BTreeSet::new();
        for (lib, &(data_start, data_end)) in cut.iter().flat_map(|lib| lib.data.iter().map(move |d| (lib, d))) {
            let in_data = |va: u32| (data_start..data_end).contains(&va);
            let shared = graph.functions.iter().any(|(&f, n)| !lib.contains(f) && n.data_addrs.iter().any(|&a| in_data(a)))
                || graph.data_pointers.iter().any(|&(loc, v)| in_data(v) && !in_data(loc));
            if shared {
                continue;
            }
            for (&loc, &v) in graph.stored_at.range(data_start..data_end) {
                if lib.contains(v) {
                    data_own.insert(loc);
                }
            }
        }
        let mut not_own: BTreeSet<u32> = BTreeSet::new();
        for (&loc, &v) in &graph.stored_at {
            let Some(lib) = in_cut(v) else { continue };
            // A second occurrence in e.g. a DSP image cannot export a
            // private vtable method. Still honour any reference to the word.
            if graph.blob_words.contains(&loc) && !holders.contains_key(&loc) {
                continue;
            }
            let own = data_own.contains(&loc)
                || holders.get(&loc).is_some_and(|hs| hs.iter().all(|&h| in_cut(h) == Some(lib)));
            if own {
                own_words.insert(loc);
            } else {
                not_own.insert(v);
            }
        }
        own_values = graph.stored_at.iter().filter(|(l, _)| own_words.contains(l)).map(|(_, &v)| v).collect();
        own_values.retain(|v| !not_own.contains(v));
    }
    // The owner an address reaches, or `None` at a cut or outside code.
    // The XBE entry is never cut: nothing runs before it to stand in.
    let reach = |va: u32| -> Option<u32> {
        if let Some(node) = graph.functions.get(&va) {
            (!replaced.contains(&va) || node.source == Source::Entry).then_some(va)
        } else {
            graph.interior.get(&va).copied()
        }
    };
    // A stored word strictly inside a replaced body, that is no jump target
    // of it, is a coincidence (a number that equals an instruction start):
    // it does not keep the body. A word equal to the replaced entry itself
    // is answered by the hook, and `reach` already cuts it.
    let coincidental = |at: u32| {
        graph.interior.get(&at).is_some_and(|owner| {
            replaced.contains(owner)
                && graph.functions.get(owner).is_some_and(|n| n.source != Source::Entry)
                && !graph.jump_targets.contains(&at)
        })
    };
    // Roots in a fixed order: discovery sources, then stored addresses, then
    // the caller's. The first reason to reach an owner is the one kept.
    // A function found only because an instruction held its address is
    // reached through that instruction's function ([`Node::refs`]), unless
    // no function holds it.
    let held: BTreeSet<u32> = graph.functions.values().flat_map(|n| n.refs.iter().copied()).collect();
    let roots = graph
        .functions
        .iter()
        .filter(|(_, n)| !matches!(n.source, Source::Call | Source::TailCall))
        .filter(|(va, n)| n.source != Source::CodeRef || !held.contains(*va))
        .filter(|(va, n)| n.source == Source::Entry || !is_cold(**va))
        .map(|(&va, n)| (va, Why::Found(n.source)))
        .chain(graph
                .stored
                .iter()
                .filter(|&&at| {
                    !in_cold(at) && !graph.dolby_only.contains(&at) && !coincidental(at) && !own_values.contains(&at) && !(in_cut(at).is_some() && graph.blob_only.contains(&at))
                })
                .map(|&at| (at, Why::Stored { at })))
        .chain(extra_roots.iter().map(|&at| (at, Why::Extra { at })));
    // A hook's resume site keeps the function that holds it, even when that
    // function is itself a replaced entry: the Rust body owns the entry and
    // the site, and the lifted body must stay for the site's image resume.
    // (`reach` cuts a replaced entry, so these bypass it.) A site no branch
    // names resolves to the function before it, replaced or not: a
    // function that is not replaced holds a site `reach` cannot resolve.
    let holders = extra_roots.iter().filter_map(|&at| {
        let owner = graph.interior.get(&at).copied().or_else(|| {
            graph.functions.contains_key(&at).then_some(at).or_else(|| graph.functions.range(..=at).next_back().map(|(&f, _)| f))
        })?;
        (owner != at).then_some((owner, Why::Extra { at }))
    });
    let mut why: BTreeMap<u32, Why> = BTreeMap::new();
    let mut work: VecDeque<(u32, Why)> = roots.filter_map(|(va, w)| Some((reach(va)?, w))).chain(holders).collect();
    while let Some((owner, w)) = work.pop_front() {
        if why.contains_key(&owner) {
            continue;
        }
        why.insert(owner, w);
        if let Some(node) = graph.functions.get(&owner) {
            for &at in &node.targets {
                if let Some(next) = reach(at).filter(|n| !why.contains_key(n)) {
                    work.push_back((next, Why::From { caller: owner, at }));
                }
            }
            for &at in &node.refs {
                // An operand that equals an instruction inside a cut
                // library's function, with no function starting there, is a
                // number: an entry from outside the library is its function's
                // start, so the operand enters nothing (`push 0x3be000`, a
                // buffer size, lands inside an XOnline function).
                if in_cut(at).is_some() && !graph.functions.contains_key(&at) {
                    continue;
                }
                if let Some(next) = reach(at).filter(|n| !why.contains_key(n)) {
                    work.push_back((next, Why::Held { caller: owner, at }));
                }
            }
            // A kept function that names a library's own table reaches
            // what the table holds.
            if !own_words.is_empty() {
                for &d in &node.data_refs {
                    let words = (0..).map(|i| d.wrapping_add(4 * i)).map_while(|w| graph.stored_at.get(&w).map(|&v| (w, v)));
                    for (w, at) in words {
                        if own_words.contains(&w) {
                            if let Some(next) = reach(at).filter(|n| !why.contains_key(n)) {
                                work.push_back((next, Why::Held { caller: owner, at }));
                            }
                        }
                    }
                }
            }
        }
    }
    let kept: BTreeSet<u32> = why.keys().copied().collect();

    let mut dropped: BTreeMap<u32, Dropped> = graph
        .functions
        .iter()
        .filter(|(va, _)| !kept.contains(*va))
        .map(|(&va, n)| (va, Dropped { by: BTreeSet::new(), bytes: n.bytes }))
        .collect();
    // Attribute: from each cut body, through dropped code, stopping at
    // other cuts (their bodies are theirs).
    for &r in replaced {
        if !dropped.contains_key(&r) {
            continue;
        }
        let mut seen = BTreeSet::new();
        let mut work = vec![r];
        while let Some(owner) = work.pop() {
            if !seen.insert(owner) {
                continue;
            }
            let Some(d) = dropped.get_mut(&owner) else { continue };
            d.by.insert(r);
            let n = &graph.functions[&owner];
            work.extend(n.targets.iter().chain(&n.refs).copied().filter_map(reach));
        }
    }

    let mut h = Fnv::default();
    for &r in replaced {
        h.word(r);
    }
    h.word(u32::MAX);
    for &d in dropped.keys() {
        h.word(d);
    }
    Keep { kept, why, dropped, digest: h.0 }
}

/// A statically linked library: its XBE code sections (`docs/recompiler/emit/lift-pruning.md`,
/// "Library cuts").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub name: String,
    /// `[start, end)` of each code section.
    pub ranges: Vec<(u32, u32)>,
    /// `[start, end)` of each data section only this library owns (Bink's
    /// `BINKDATA`). When no other code names an address in one and no data
    /// outside it points into it, a stored word in it that lands in the
    /// library is the library's own pointer, whatever gaps its tables have.
    pub data: Vec<(u32, u32)>,
}

impl Library {
    fn contains(&self, address: u32) -> bool {
        self.ranges.iter().any(|&(start, end)| (start..end).contains(&address))
    }
}

/// The libraries and the XBE code sections each is made of.
const LIBRARIES: &[(&str, &[&str], &str)] = &[
    ("XOnline", &["XONLINE"], ""),
    ("WMA", &["WMADEC"], ""),
    ("Bink", &[], "BINK"),
    ("XNet", &["XNET"], ""),
    ("D3D8", &["D3D"], ""),
    ("DirectSound", &["DSOUND"], ""),
    ("XPP", &["XPP"], ""),
];

/// The data sections only one library owns, by library name.
const LIBRARY_DATA: &[(&str, &str)] = &[("Bink", "BINKDATA")];

/// The libraries `xbe` carries, from its section table: a code section is
/// a library's by exact name, or by prefix for Bink's several. Libraries
/// with no section are left out.
pub fn libraries(xbe: &Xbe) -> Vec<Library> {
    LIBRARIES
        .iter()
        .filter_map(|&(name, exact, prefix)| {
            let mut ranges: Vec<(u32, u32)> = xbe
                .sections
                .iter()
                .filter(|s| is_code_section(s))
                .filter(|s| exact.contains(&s.name.as_str()) || (!prefix.is_empty() && s.name.starts_with(prefix)))
                .map(|s| (s.va, s.va.wrapping_add(s.vsize)))
                .collect();
            // The linker placed two destructor adjustors in .text. Require
            // both vtable slots and both sub ecx / jmp bodies. An outside
            // reference still keeps the entire library, including the thunks.
            if name == "DirectSound"
                && xbe.read_u32(0x417160).ok() == Some(0x3321c5)
                && xbe.read_u32(0x4171fc).ok() == Some(0x3321cd)
                && [(0x3321c5u32, 4, 0x37c20au32), (0x3321cd, 8, 0x37f0b8)].iter().all(|&(at, offset, target)| {
                    ranges.iter().any(|&(s, e)| (s..e).contains(&target))
                        && xbe.bytes_at(at, 4).is_ok_and(|b| b == [0x83, 0xe9, offset, 0xe9])
                        && xbe.read_u32(at + 4).ok() == Some(target - (at + 8))
                })
            {
                ranges.push((0x3321c5, 0x3321d5));
            }
            let data: Vec<(u32, u32)> = LIBRARY_DATA
                .iter()
                .filter(|(lib, _)| *lib == name)
                .flat_map(|(_, section)| xbe.sections.iter().filter(move |s| s.name == *section))
                .map(|s| (s.va, s.va.wrapping_add(s.vsize)))
                .collect();
            (!ranges.is_empty()).then(|| Library { name: name.to_owned(), ranges, data })
        })
        .collect()
}

/// An entry into a library from outside it that keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inbound {
    /// The kept function in the library.
    pub entry: u32,
    /// How it is reached: `Stored` (a code pointer in a data table that
    /// is not the library's own), `Extra`, or an edge from `caller` outside
    /// the library.
    pub why: Why,
}

/// One library's audit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryAudit {
    pub name: String,
    pub ranges: Vec<(u32, u32)>,
    /// Functions found in the library, and their code bytes.
    pub functions: usize,
    pub bytes: u64,
    /// Whether the library is dropped: no entry from kept code is left
    /// unanswered.
    pub cut: bool,
    /// The entries that keep it, shortest-path roots first; empty when cut.
    pub inbound: Vec<Inbound>,
}

/// The result of [`keep_libraries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub keep: Keep,
    pub audit: Vec<LibraryAudit>,
}

/// [`keep_cold`] with each library of `libs` dropped whole once every entry
/// into it from kept code is answered. An entry is answered when its
/// address is in `replaced` (a Rust hook stands in) or in `declared` (named
/// as answered by the caller); a library's own vtables, held only by its
/// own functions, are no roots. A library left with an entry that is
/// neither stays whole, and the audit names the entries that keep it. A
/// library kept by another kept library's call stays too: cuts are found
/// by iterating until no kept library is called into by a cut one.
pub fn keep_libraries(
    graph: &Graph,
    replaced: &BTreeSet<u32>,
    declared: &BTreeSet<u32>,
    extra_roots: &BTreeSet<u32>,
    cold: &[(u32, u32)],
    libs: &[Library],
) -> Cut {
    // The replaced entries are answered everywhere. A declared entry is
    // answered only while its library is cut: in a library that stays, its
    // body is lifted as any other, so a boot that does not answer it (Live
    // off) still runs it.
    let walk_cut = |hot: &BTreeSet<usize>, also: Option<usize>| {
        let cut: Vec<_> = libs.iter().enumerate()
            .filter(|(i, _)| !hot.contains(i) || Some(*i) == also)
            .map(|(_, lib)| lib).collect();
        let own = declared.iter().filter(|&&d| cut.iter().any(|lib| lib.contains(d)));
        let answered = replaced.iter().chain(own).copied().collect();
        walk(graph, &answered, extra_roots, cold, &cut)
    };
    // Libraries that stay: a kept function in a cut library means an
    // unanswered entry. Hot only grows, so this ends.
    let mut hot: BTreeSet<usize> = BTreeSet::new();
    let mut keep = walk_cut(&hot, None);
    loop {
        let more: Vec<usize> = libs
            .iter()
            .enumerate()
            .filter(|(i, l)| !hot.contains(i) && keep.kept.iter().any(|&k| l.contains(k)))
            .map(|(i, _)| i)
            .collect();
        if more.is_empty() {
            break;
        }
        hot.extend(more);
        keep = walk_cut(&hot, None);
    }
    let audit = libs
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let own: Vec<(&u32, &Node)> = graph.functions.iter().filter(|(va, _)| l.contains(**va)).collect();
            let bytes: u64 = own.iter().map(|(_, n)| u64::from(n.bytes)).sum();
            let mut inbound = Vec::new();
            if hot.contains(&i) {
                // The entries from outside this library, with it cut alone
                // beside the libraries that are cut.
                let k = walk_cut(&hot, Some(i));
                for &e in k.kept.iter().filter(|&&e| l.contains(e)) {
                    let why = k.why[&e];
                    let outside = match why {
                        Why::From { caller, .. } | Why::Held { caller, .. } => !l.contains(caller),
                        _ => true,
                    };
                    if outside {
                        inbound.push(Inbound { entry: e, why });
                    }
                }
            }
            LibraryAudit {
                name: l.name.clone(),
                ranges: l.ranges.clone(),
                functions: own.len(),
                bytes,
                cut: !hot.contains(&i),
                inbound,
            }
        })
        .collect();
    Cut { keep, audit }
}

/// The audit as TSV: a `library` row per library, then an `inbound` row per
/// entry that keeps one.
pub fn report_libraries(audit: &[LibraryAudit]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# library\tname\tstate\tfunctions\tbytes\tinbound");
    for a in audit {
        let state = if a.cut { "cut" } else { "kept" };
        let _ = writeln!(out, "library\t{}\t{state}\t{}\t{}\t{}", a.name, a.functions, a.bytes, a.inbound.len());
    }
    let _ = writeln!(out, "# inbound\tname\tentry\tkind\tat\tcaller");
    for a in audit {
        for i in &a.inbound {
            let (kind, at, caller) = match i.why {
                Why::Found(s) => (format!("found:{s:?}"), i.entry, None),
                Why::Stored { at } => ("stored".to_owned(), at, None),
                Why::Extra { at } => ("extra".to_owned(), at, None),
                Why::From { caller, at } => ("edge".to_owned(), at, Some(caller)),
                Why::Held { caller, at } => ("held".to_owned(), at, Some(caller)),
            };
            let caller = caller.map_or_else(|| "-".to_owned(), |c| format!("{c:#010x}"));
            let _ = writeln!(out, "inbound\t{}\t{:#010x}\t{kind}\t{at:#010x}\t{caller}", a.name, i.entry);
        }
    }
    out
}

struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn word(&mut self, w: u32) {
        self.bytes(&w.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Parse a replaced list: one entry per line, hex with or without `0x`,
/// then an optional name; `#` starts a comment.
pub fn parse_replaced(text: &str) -> Result<BTreeMap<u32, String>, String> {
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (addr, name) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let digits = addr.strip_prefix("0x").or_else(|| addr.strip_prefix("0X")).unwrap_or(addr);
        let va = u32::from_str_radix(digits, 16).map_err(|_| format!("line {}: bad address {addr:?}", n + 1))?;
        out.insert(va, name.trim().to_owned());
    }
    Ok(out)
}

/// The `h2 analyze --prune-report` TSV. Shards are the emit crate's
/// entry-VA buckets (`entry >> shard_shift`); a shard is emptied when every
/// function in it is dropped.
pub fn report(graph: &Graph, keep: &Keep, replaced: &BTreeMap<u32, String>, shard_shift: u32) -> String {
    let shard = |va: u32| va >> shard_shift;
    let mut live: BTreeMap<u32, usize> = BTreeMap::new();
    for &va in &keep.kept {
        *live.entry(shard(va)).or_default() += 1;
    }
    let emptied: BTreeSet<u32> = keep.dropped.keys().map(|&va| shard(va)).filter(|s| !live.contains_key(s)).collect();
    let name = |va: u32| replaced.get(&va).filter(|n| !n.is_empty()).map_or("-", String::as_str);

    let mut out = String::new();
    let _ = writeln!(out, "# point\tentry\tname\tbody\talone\tshared\tbytes\tshards\temptied");
    for &r in replaced.keys() {
        let body = if !graph.functions.contains_key(&r) {
            "unknown"
        } else if keep.kept.contains(&r) {
            "kept"
        } else {
            "dropped"
        };
        let mine = || keep.dropped.iter().filter(|(_, d)| d.by.contains(&r));
        let alone: Vec<_> = mine().filter(|(_, d)| d.by.len() == 1).collect();
        let shared = mine().count() - alone.len();
        let bytes: u64 = alone.iter().map(|(_, d)| u64::from(d.bytes)).sum();
        let shards: BTreeSet<u32> = alone.iter().map(|(va, _)| shard(**va)).collect();
        // Emptied by this point alone: every dropped function there is its.
        let own = shards
            .iter()
            .filter(|&&s| {
                emptied.contains(&s)
                    && keep.dropped.iter().all(|(&va, d)| shard(va) != s || d.by == BTreeSet::from([r]))
            })
            .count();
        let _ = writeln!(
            out,
            "point\t{r:#010x}\t{}\t{body}\t{}\t{shared}\t{bytes}\t{}\t{own}",
            name(r),
            alone.len(),
            shards.len()
        );
    }
    let _ = writeln!(out, "# function\tentry\tsource\tbytes\tshard\tby");
    for (&va, d) in &keep.dropped {
        let by: Vec<String> = d.by.iter().map(|b| format!("{b:#010x}")).collect();
        let source = graph.functions.get(&va).map_or_else(|| "-".to_owned(), |n| format!("{:?}", n.source));
        let by = if by.is_empty() { "-".to_owned() } else { by.join(",") };
        let _ = writeln!(out, "function\t{va:#010x}\t{source}\t{}\t{:05x}\t{by}", d.bytes, shard(va));
    }
    let bytes: u64 = keep.dropped.values().map(|d| u64::from(d.bytes)).sum();
    let touched: BTreeSet<u32> = keep.dropped.keys().map(|&va| shard(va)).collect();
    let _ = writeln!(out, "# total\tfunctions\tkept\tdropped\tbytes\tshards\temptied\tdigest");
    let _ = writeln!(
        out,
        "total\t{}\t{}\t{}\t{bytes}\t{}\t{}\t{:016x}",
        graph.functions.len(),
        keep.kept.len(),
        keep.dropped.len(),
        touched.len(),
        emptied.len(),
        keep.digest
    );
    out
}

/// `h2 analyze --prune-report --why <addr>`: why `va` is kept or dropped,
/// tab-separated. `interior` maps an interior address to its owner; each
/// `why` row is one step from the function back to a root (kind `found`,
/// `stored`, `extra` or `edge`, then the address the step lands on and the
/// caller or `-`); a `dropped` row lists the replaced entries whose bodies
/// reach it; `unknown` is an address that is not code.
pub fn why(graph: &Graph, keep: &Keep, va: u32) -> String {
    let mut out = String::new();
    let owner = if graph.functions.contains_key(&va) {
        va
    } else if let Some(&owner) = graph.interior.get(&va) {
        let _ = writeln!(out, "interior\t{va:#010x}\t{owner:#010x}");
        owner
    } else {
        let _ = writeln!(out, "unknown\t{va:#010x}");
        return out;
    };
    if let Some(path) = keep.path(owner) {
        let _ = writeln!(out, "# why\tentry\tkind\tat\tcaller");
        for (f, w) in path {
            let (kind, at, caller) = match w {
                Why::Found(s) => (format!("found:{s:?}"), f, None),
                Why::Stored { at } => ("stored".to_owned(), at, None),
                Why::Extra { at } => ("extra".to_owned(), at, None),
                Why::From { caller, at } => ("edge".to_owned(), at, Some(caller)),
                Why::Held { caller, at } => ("held".to_owned(), at, Some(caller)),
            };
            let caller = caller.map_or_else(|| "-".to_owned(), |c| format!("{c:#010x}"));
            let _ = writeln!(out, "why\t{f:#010x}\t{kind}\t{at:#010x}\t{caller}");
        }
    } else if let Some(d) = keep.dropped.get(&owner) {
        let by: Vec<String> = d.by.iter().map(|b| format!("{b:#010x}")).collect();
        let by = if by.is_empty() { "-".to_owned() } else { by.join(",") };
        let _ = writeln!(out, "dropped\t{owner:#010x}\t{by}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_slots_do_not_discard_real_pointers_to_the_same_function() {
        assert!(numeric_word(".XTLID", 0x0058_53fc, 0x003f_5240));
        assert!(numeric_word(".rdata", 0x0043_5690, 0x0025_0020));
        assert!(!numeric_word(".rdata", 0x0045_74fc, 0x0025_0020));
        assert!(!numeric_word(".rdata", 0x0043_5690, 0x0025_0024));
        assert!(!numeric_word(".data", 0x0043_5690, 0x0025_0020));
    }

    fn node(source: Source, targets: &[u32]) -> Node {
        Node { source, targets: targets.iter().copied().collect(), refs: BTreeSet::new(), data_refs: BTreeSet::new(), data_addrs: BTreeSet::new(), bytes: 16 }
    }

    /// entry 0x1000 calls 0x2000 (replaced) and 0x3000. 0x2000 calls
    /// 0x2100, which calls 0x2200. 0x3000 calls 0x3100.
    fn graph() -> Graph {
        Graph {
            functions: BTreeMap::from([
                (0x1000, node(Source::Entry, &[0x2000, 0x3000])),
                (0x2000, node(Source::Call, &[0x2100])),
                (0x2100, node(Source::Call, &[0x2200])),
                (0x2200, node(Source::Call, &[])),
                (0x3000, node(Source::Call, &[0x3100])),
                (0x3100, node(Source::Call, &[])),
            ]),
            interior: BTreeMap::new(),
            ..Graph::default()
        }
    }

    fn set(v: &[u32]) -> BTreeSet<u32> {
        v.iter().copied().collect()
    }

    #[test]
    fn nothing_replaced_keeps_everything() {
        let g = graph();
        let k = keep_in(&g, &set(&[]), &set(&[]));
        assert_eq!(k.kept, g.functions.keys().copied().collect());
        assert!(k.dropped.is_empty());
    }

    #[test]
    fn cut_drops_the_body_and_its_only_reached_callees() {
        let k = keep_in(&graph(), &set(&[0x2000]), &set(&[]));
        assert_eq!(k.kept, set(&[0x1000, 0x3000, 0x3100]));
        assert_eq!(k.dropped.keys().copied().collect::<BTreeSet<_>>(), set(&[0x2000, 0x2100, 0x2200]));
        assert!(k.dropped.values().all(|d| d.by == set(&[0x2000])));
    }

    #[test]
    fn callee_reached_from_two_sides_is_kept() {
        let mut g = graph();
        g.functions.get_mut(&0x3100).unwrap().targets.insert(0x2200);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.kept.contains(&0x2200));
        assert_eq!(k.dropped.keys().copied().collect::<BTreeSet<_>>(), set(&[0x2000, 0x2100]));
    }

    #[test]
    fn address_taken_callee_is_kept() {
        let mut g = graph();
        g.stored.insert(0x2100);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.kept.contains(&0x2100) && k.kept.contains(&0x2200));
        assert_eq!(k.dropped.keys().copied().collect::<BTreeSet<_>>(), set(&[0x2000]));
    }

    #[test]
    fn non_call_sources_are_roots() {
        for source in [Source::GapScan, Source::DataPointer] {
            let mut g = graph();
            g.functions.get_mut(&0x2200).unwrap().source = source;
            let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
            assert!(k.kept.contains(&0x2200), "{source:?}");
            assert!(!k.kept.contains(&0x2100), "{source:?}");
        }
    }

    /// An address an instruction holds roots only while the holder is
    /// kept; a function found only by such an immediate is no root of its
    /// own, unless no function holds it.
    #[test]
    fn a_held_address_follows_its_holder() {
        let mut g = graph();
        g.functions.get_mut(&0x2200).unwrap().source = Source::CodeRef;
        // Held by the kept 0x3100: kept, and the path says so.
        g.functions.get_mut(&0x3100).unwrap().refs.insert(0x2200);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert_eq!(
            k.path(0x2200).unwrap(),
            vec![
                (0x2200, Why::Held { caller: 0x3100, at: 0x2200 }),
                (0x3100, Why::From { caller: 0x3000, at: 0x3100 }),
                (0x3000, Why::From { caller: 0x1000, at: 0x3000 }),
                (0x1000, Why::Found(Source::Entry)),
            ]
        );
        // Held only by the dropped 0x2100: dropped with it.
        let mut g = graph();
        g.functions.get_mut(&0x2200).unwrap().source = Source::CodeRef;
        g.functions.get_mut(&0x2100).unwrap().refs.insert(0x2200);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.dropped.contains_key(&0x2200));
        // Held by nobody: a root.
        let mut g = graph();
        g.functions.get_mut(&0x2200).unwrap().source = Source::CodeRef;
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.kept.contains(&0x2200));
    }

    /// A cold range: data words and finds in it are no roots, a call from
    /// kept code still keeps its callee, and the rest is dropped unowned.
    #[test]
    fn a_cold_range_is_kept_only_by_a_kept_caller() {
        let mut g = graph();
        g.functions.insert(0x8000, node(Source::DataPointer, &[0x8100]));
        g.functions.insert(0x8100, node(Source::Call, &[]));
        g.functions.insert(0x8200, node(Source::Call, &[]));
        g.stored.insert(0x8200);
        let cold = [(0x8000, 0x9000)];
        let k = keep_cold(&g, &set(&[]), &set(&[]), &cold);
        assert!(k.dropped.keys().all(|a| (0x8000..0x8300).contains(a)) && k.dropped.len() == 3, "{:?}", k.dropped);
        assert!(k.dropped.values().all(|d| d.by.is_empty()));
        // A kept caller keeps its callee, and what the callee calls.
        g.functions.get_mut(&0x3100).unwrap().targets.insert(0x8000);
        let k = keep_cold(&g, &set(&[]), &set(&[]), &cold);
        assert!(k.kept.contains(&0x8000) && k.kept.contains(&0x8100) && !k.kept.contains(&0x8200));
    }

    #[test]
    fn interior_entry_keeps_its_owner_even_when_replaced() {
        let mut g = graph();
        g.interior.insert(0x2008, 0x2000);
        g.jump_targets.insert(0x2008);
        g.stored.insert(0x2008);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.kept.contains(&0x2000) && k.kept.contains(&0x2200));
        assert!(k.dropped.is_empty());
    }

    /// A data word that merely equals an instruction start inside a
    /// replaced body (not a jump target) keeps nothing; one equal to the
    /// replaced entry is answered by the hook and keeps nothing either.
    #[test]
    fn a_coincidental_stored_word_inside_a_replaced_body_does_not_keep_it() {
        let mut g = graph();
        g.interior.insert(0x2008, 0x2000);
        g.stored.insert(0x2008);
        g.stored.insert(0x2000);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert_eq!(k.dropped.keys().copied().collect::<BTreeSet<_>>(), set(&[0x2000, 0x2100, 0x2200]));
        // The same word inside a body that is not replaced still roots it.
        let k = keep_in(&g, &set(&[]), &set(&[]));
        assert!(k.kept.contains(&0x2000));
    }

    #[test]
    fn only_an_unnamed_dolby_word_stops_being_a_root() {
        let mut g = graph();
        // A call-found function that nothing but stored words reaches.
        g.functions.insert(0x4000, node(Source::Call, &[0x4100]));
        g.functions.insert(0x4100, node(Source::Call, &[]));
        g.stored.insert(0x4000);
        g.stored_at.insert(0xd000, 0x4000);
        g.blob_only.insert(0x4000);
        let dolby = |g: &Graph| g.dolby_only_roots(0xd000, 0xe000, &g.data_pointed);
        let kept = |mut g: Graph, extra: &[u32]| {
            g.dolby_only = dolby(&g);
            keep_in(&g, &set(&[]), &set(extra)).kept
        };

        assert_eq!(dolby(&g), set(&[0x4000]));
        assert!(!kept(g.clone(), &[]).contains(&0x4000));
        assert!(!kept(g.clone(), &[]).contains(&0x4100));
        // A graph of another image has no set, so the word still roots.
        assert!(keep_in(&g, &set(&[]), &set(&[])).kept.contains(&0x4100));
        assert!(kept(g.clone(), &[0x4000]).contains(&0x4100));

        // Real edges keep it: a call, a held address, a named or pointed
        // word, and a second word anywhere else.
        let mut called = g.clone();
        called.functions.get_mut(&0x3000).unwrap().targets.insert(0x4000);
        assert!(kept(called, &[]).contains(&0x4100));
        let mut held = g.clone();
        held.functions.get_mut(&0x3000).unwrap().refs.insert(0x4000);
        assert!(dolby(&held).is_empty());
        assert!(kept(held, &[]).contains(&0x4100));
        let mut named = g.clone();
        named.functions.get_mut(&0x3000).unwrap().data_refs.insert(0xd000);
        assert!(dolby(&named).is_empty());
        let mut pointed = g.clone();
        pointed.data_pointed.insert(0xd000);
        assert!(dolby(&pointed).is_empty());
        // The only pointing word belongs to the DSP table itself.
        assert_eq!(pointed.dolby_only_roots(0xd000, 0xe000, &BTreeSet::new()), set(&[0x4000]));
        let mut other_blob = g.clone();
        other_blob.stored_at.insert(0xf000, 0x4000);
        assert!(dolby(&other_blob).is_empty());
        let mut mixed = g.clone();
        mixed.stored_at.insert(0xa000, 0x4000);
        mixed.blob_only.clear();
        assert!(dolby(&mixed).is_empty());
        assert!(kept(mixed, &[]).contains(&0x4100));
    }

    #[test]
    fn the_retail_audits_require_the_original_image() {
        assert!(!audited_retail_image(b""));
        assert!(!audited_retail_image(b"XBEH"));
    }

    #[test]
    fn extra_roots_are_kept() {
        let k = keep_in(&graph(), &set(&[0x2000]), &set(&[0x2100]));
        assert!(k.kept.contains(&0x2100) && k.kept.contains(&0x2200));
    }

    #[test]
    fn entry_point_is_always_kept() {
        let k = keep_in(&graph(), &set(&[0x1000]), &set(&[]));
        assert!(k.kept.contains(&0x1000));
        assert!(k.dropped.is_empty());
    }

    #[test]
    fn nested_cuts_attribute_each_body_to_its_own_point() {
        let k = keep_in(&graph(), &set(&[0x2000, 0x2100]), &set(&[]));
        assert_eq!(k.dropped[&0x2000].by, set(&[0x2000]));
        assert_eq!(k.dropped[&0x2100].by, set(&[0x2100]));
        assert_eq!(k.dropped[&0x2200].by, set(&[0x2100]));
    }

    #[test]
    fn deterministic_and_digest_follows_the_dropped_set() {
        let g = graph();
        let a = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert_eq!(a, keep_in(&g, &set(&[0x2000]), &set(&[])));
        assert_ne!(a.digest, keep_in(&g, &set(&[0x2100]), &set(&[])).digest);
        assert_ne!(a.digest, keep_in(&g, &set(&[]), &set(&[])).digest);
    }

    #[test]
    fn why_names_every_kept_function_and_only_those() {
        let k = keep_in(&graph(), &set(&[0x2000]), &set(&[]));
        assert_eq!(k.why.keys().copied().collect::<BTreeSet<_>>(), k.kept);
        assert!(k.path(0x2100).is_none(), "dropped functions have no path");
        assert!(k.path(0x9999).is_none());
    }

    #[test]
    fn path_runs_back_through_callers_to_the_entry() {
        let k = keep_in(&graph(), &set(&[0x2000]), &set(&[]));
        assert_eq!(
            k.path(0x3100).unwrap(),
            vec![
                (0x3100, Why::From { caller: 0x3000, at: 0x3100 }),
                (0x3000, Why::From { caller: 0x1000, at: 0x3000 }),
                (0x1000, Why::Found(Source::Entry)),
            ]
        );
    }

    #[test]
    fn path_is_a_shortest_chain() {
        // 0x2200 is reachable as entry → 0x3000 → 0x3100 → 0x2100 → 0x2200
        // and as entry → 0x3000 → 0x2200; the walk names the second.
        let mut g = graph();
        g.functions.get_mut(&0x3100).unwrap().targets.insert(0x2100);
        g.functions.get_mut(&0x3000).unwrap().targets.insert(0x2200);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        let p = k.path(0x2200).unwrap();
        assert_eq!(p.len(), 3, "{p:?}");
        assert_eq!(p[1].0, 0x3000);
    }

    /// A function only an indirect call reaches: its address sits in a
    /// vtable word, so the stored-address root keeps it and the path says so.
    #[test]
    fn indirect_target_in_a_table_is_kept_with_a_stored_root() {
        let mut g = graph();
        // 0x4000 is called only through a table; it calls 0x4100.
        g.functions.insert(0x4000, node(Source::Call, &[0x4100]));
        g.functions.insert(0x4100, node(Source::Call, &[]));
        g.stored.insert(0x4000);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.kept.contains(&0x4000) && k.kept.contains(&0x4100));
        assert_eq!(
            k.path(0x4100).unwrap(),
            vec![(0x4100, Why::From { caller: 0x4000, at: 0x4100 }), (0x4000, Why::Stored { at: 0x4000 })]
        );
        // Without the table word nothing reaches it.
        g.stored.clear();
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert!(k.dropped.contains_key(&0x4000) && k.dropped[&0x4000].by.is_empty());
    }

    #[test]
    fn replaced_owner_kept_by_an_interior_entry_says_which() {
        let mut g = graph();
        g.interior.insert(0x2008, 0x2000);
        g.jump_targets.insert(0x2008);
        g.stored.insert(0x2008);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        assert_eq!(k.path(0x2000).unwrap(), vec![(0x2000, Why::Stored { at: 0x2008 })]);
        assert_eq!(k.why[&0x2100], Why::From { caller: 0x2000, at: 0x2100 });
    }

    #[test]
    fn extra_root_is_named() {
        let k = keep_in(&graph(), &set(&[0x2000]), &set(&[0x2100]));
        assert_eq!(k.why[&0x2100], Why::Extra { at: 0x2100 });
        assert!(k.why[&0x2100].is_root());
        assert_eq!(k.path(0x2200).unwrap().last().unwrap().1, Why::Extra { at: 0x2100 });
    }

    #[test]
    fn why_report_rows() {
        let mut g = graph();
        g.interior.insert(0x3104, 0x3100);
        let k = keep_in(&g, &set(&[0x2000]), &set(&[]));
        let r = why(&g, &k, 0x3104);
        assert_eq!(
            r,
            "interior\t0x00003104\t0x00003100\n\
             # why\tentry\tkind\tat\tcaller\n\
             why\t0x00003100\tedge\t0x00003100\t0x00003000\n\
             why\t0x00003000\tedge\t0x00003000\t0x00001000\n\
             why\t0x00001000\tfound:Entry\t0x00001000\t-\n"
        );
        assert_eq!(why(&g, &k, 0x2100), "dropped\t0x00002100\t0x00002000\n");
        assert_eq!(why(&g, &k, 0x5555), "unknown\t0x00005555\n");
    }

    #[test]
    fn report_rows_and_totals() {
        let g = graph();
        let replaced = BTreeMap::from([(0x2000, "native_thing".to_owned())]);
        let k = keep_in(&g, &replaced.keys().copied().collect(), &set(&[]));
        let r = report(&g, &k, &replaced, 12);
        assert!(r.contains("point\t0x00002000\tnative_thing\tdropped\t3\t0\t48\t1\t1\n"), "{r}");
        assert!(r.contains("function\t0x00002100\tCall\t16\t00002\t0x00002000\n"), "{r}");
        assert!(r.contains(&format!("total\t6\t3\t3\t48\t1\t1\t{:016x}\n", k.digest)), "{r}");
    }

    #[test]
    fn parses_replaced_lists() {
        let l = parse_replaced("# header\n0x2d0aee entry\n1234\n\n0XABC  two words # note\n").unwrap();
        assert_eq!(l[&0x2d0aee], "entry");
        assert_eq!(l[&0x1234], "");
        assert_eq!(l[&0xabc], "two words");
        assert!(parse_replaced("zz\n").is_err());
    }

    #[test]
    fn built_from_an_image() {
        // 0x11000: call 0x11010; call 0x11020; ret
        // 0x11010: call 0x11030; ret
        // 0x11020: ret        0x11030: ret
        let mut code = vec![0xcc; 0x40];
        code[..11].copy_from_slice(&[0xe8, 0x0b, 0, 0, 0, 0xe8, 0x16, 0, 0, 0, 0xc3]);
        code[0x10..0x16].copy_from_slice(&[0xe8, 0x1b, 0, 0, 0, 0xc3]);
        code[0x20] = 0xc3;
        code[0x30] = 0xc3;
        let data = crate::tests::xbe_with(&code);
        let xbe = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&xbe).unwrap();
        let g = Graph::build(&xbe, &a);
        assert_eq!(g.functions[&0x11000].targets, set(&[0x11010, 0x11020]));
        assert_eq!(g.functions[&0x11010].bytes, 6);
        let k = keep(&xbe, &a, &set(&[0x11010]), &set(&[]));
        assert_eq!(k.kept, set(&[0x11000, 0x11020]));
        assert_eq!(k.dropped.keys().copied().collect::<BTreeSet<_>>(), set(&[0x11010, 0x11030]));
    }

    /// The entry calls `0x11020`, a three-case switch whose table is at
    /// `0x11030`: three slots, and the word after them is not one.
    fn switch_image() -> Vec<u8> {
        let mut code = vec![0xCCu8; 0x60];
        let mut put = |va: u32, bytes: &[u8]| {
            let o = (va - 0x11000) as usize;
            code[o..o + bytes.len()].copy_from_slice(bytes);
        };
        put(0x11000, &[0xE8, 0x1B, 0, 0, 0, 0xC3]);
        put(0x11020, &[0x83, 0xF8, 0x02]);
        put(0x11023, &[0x77, 0x1B]);
        put(0x11025, &[0xFF, 0x24, 0x85, 0x30, 0x10, 0x01, 0x00]);
        for (i, t) in [0x11040u32, 0x11041, 0x11042].iter().enumerate() {
            put(0x11030 + i as u32 * 4, &t.to_le_bytes());
        }
        put(0x11040, &[0xC3, 0xC3, 0xC3]);
        crate::tests::xbe_with(&code)
    }

    #[test]
    fn a_jump_table_names_its_slots() {
        let data = switch_image();
        let xbe = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&xbe).unwrap();
        assert_eq!(jump_table_slots(&a), set(&[0x11030, 0x11034, 0x11038]));
    }

    /// A data word that lands inside a function (a number that equals an
    /// instruction start) is no root; one that is a function's entry is.
    #[test]
    fn only_a_stored_function_entry_is_a_stored_root() {
        // 0x11000: call 0x11010; ret. 0x11010: mov eax, 1; inc eax; ret (the
        // inc is at 0x11015, an instruction start inside the function).
        let mut code = vec![0xCCu8; 0x20];
        code[..6].copy_from_slice(&[0xE8, 0x0B, 0, 0, 0, 0xC3]);
        code[0x10..0x17].copy_from_slice(&[0xB8, 1, 0, 0, 0, 0x40, 0xC3]);
        let data = crate::tests::xbe_full(&code, 0x100, &[0x11015, 0x11010]);
        let xbe = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&xbe).unwrap();
        let g = Graph::build(&xbe, &a);
        assert!(g.stored.contains(&0x11010), "{:?}", g.stored);
        assert!(!g.stored.contains(&0x11015), "{:?}", g.stored);
        assert_eq!(g.interior.get(&0x11015), Some(&0x11010));
    }

    /// An operand named in `not_code`, by instruction and value, is no held
    /// code address; the same operand at another instruction, or another
    /// value at that instruction, still is.
    #[test]
    fn a_listed_operand_is_a_number_not_a_held_address() {
        // 0x11000: call 0x11010; call 0x11030; ret
        // 0x11010: mov eax, 0x11035; mov edx, 0x11035; ret
        // 0x11030: mov eax, 1; inc eax (0x11035); ret
        let mut code = vec![0xCCu8; 0x40];
        code[..11].copy_from_slice(&[0xE8, 0x0B, 0, 0, 0, 0xE8, 0x26, 0, 0, 0, 0xC3]);
        code[0x10..0x1B].copy_from_slice(&[0xB8, 0x35, 0x10, 0x01, 0, 0xBA, 0x35, 0x10, 0x01, 0, 0xC3]);
        code[0x30..0x37].copy_from_slice(&[0xB8, 1, 0, 0, 0, 0x40, 0xC3]);
        let data = crate::tests::xbe_with(&code);
        let xbe = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&xbe).unwrap();
        let plain = Graph::build_with(&xbe, &a, &[], true);
        assert_eq!(plain.functions[&0x11010].refs, set(&[0x11035]), "both operands hold it");
        let g = Graph::build_with(&xbe, &a, &[(0x11010, 0x11035)], true);
        assert_eq!(g.functions[&0x11010].refs, set(&[0x11035]), "the second instruction still holds it");
        let g = Graph::build_with(&xbe, &a, &[(0x11010, 0x11035), (0x11015, 0x11035)], true);
        assert!(g.functions[&0x11010].refs.is_empty(), "{:?}", g.functions[&0x11010].refs);
        let g = Graph::build_with(&xbe, &a, &[(0x11010, 0x11036)], true);
        assert_eq!(g.functions[&0x11010].refs, set(&[0x11035]), "another value at the address is not listed");
    }

    /// The base-displacement rule on each operand form. `0x11010` holds
    /// `0x11081..=0x11086`, instruction starts inside `0x11080`, one form
    /// each:
    ///
    /// | Value | Form | With the rule |
    /// |---|---|---|
    /// | `0x11081` | `mov ecx, [ecx+d32]` | number |
    /// | `0x11082` | `mov ecx, [d32]` | held |
    /// | `0x11083` | `mov ecx, [eax*4+d32]` | held |
    /// | `0x11084` | `mov ecx, [ebx+eax*4+d32]` | held |
    /// | `0x11085` | `mov ecx, imm32` | held |
    /// | `0x11086` | `lea ecx, [ecx+d32]` | number |
    fn operand_forms_image() -> Vec<u8> {
        let mut code = vec![0xCCu8; 0x100];
        let mut put = |va: u32, bytes: &[u8]| {
            let o = (va - 0x11000) as usize;
            code[o..o + bytes.len()].copy_from_slice(bytes);
        };
        // call 0x11010; call 0x11080; ret
        put(0x11000, &[0xE8, 0x0B, 0, 0, 0, 0xE8, 0x76, 0, 0, 0, 0xC3]);
        let body: [&[u8]; 6] = [
            &[0x8B, 0x89, 0x81, 0x10, 0x01, 0x00],
            &[0x8B, 0x0D, 0x82, 0x10, 0x01, 0x00],
            &[0x8B, 0x0C, 0x85, 0x83, 0x10, 0x01, 0x00],
            &[0x8B, 0x8C, 0x83, 0x84, 0x10, 0x01, 0x00],
            &[0xB9, 0x85, 0x10, 0x01, 0x00],
            &[0x8D, 0x89, 0x86, 0x10, 0x01, 0x00],
        ];
        let mut at = 0x11010;
        for insn in body {
            put(at, insn);
            at += insn.len() as u32;
        }
        put(at, &[0xC3]);
        // eight `inc eax`, then ret: instruction starts 0x11080..=0x11087
        put(0x11080, &[0x40; 8]);
        put(0x11088, &[0xC3]);
        crate::tests::xbe_with(&code)
    }

    /// The same image with its code section named as a library's: the rule
    /// does not apply there, so every form stays a held address.
    #[test]
    fn the_rule_leaves_a_library_section_alone() {
        let mut data = operand_forms_image();
        // The section's name is at file offset 0x280 in the test image.
        data[0x280..0x286].copy_from_slice(b"D3D\0\0\0");
        let xbe = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&xbe).unwrap();
        let g = Graph::build_with(&xbe, &a, &[], true);
        assert_eq!(g.functions[&0x11010].refs, set(&[0x11081, 0x11082, 0x11083, 0x11084, 0x11085, 0x11086]));
        assert!(g.base_disp_dropped.is_empty());
    }

    #[test]
    fn a_displacement_off_a_base_register_alone_is_a_number() {
        let data = operand_forms_image();
        let xbe = Xbe::parse(&data).unwrap();
        let a = crate::analyze(&xbe).unwrap();
        let off = Graph::build_with(&xbe, &a, &[], false);
        assert_eq!(off.functions[&0x11010].refs, set(&[0x11081, 0x11082, 0x11083, 0x11084, 0x11085, 0x11086]));
        assert!(off.base_disp_dropped.is_empty());
        let on = Graph::build_with(&xbe, &a, &[], true);
        assert_eq!(on.functions[&0x11010].refs, set(&[0x11082, 0x11083, 0x11084, 0x11085]), "{:?}", on.functions[&0x11010].refs);
        assert_eq!(on.base_disp_dropped[&0x11010], set(&[0x11081, 0x11086]));
        assert_eq!(on.base_disp_dropped.len(), 1);
    }

    /// Library `[0x8000, 0x9000)`. The entry 0x1000 calls 0x8000, which
    /// calls the constructor 0x8400. 0x8400 names the vtable at 0xa000
    /// (`0x8200`, `0x8300`, both only reachable through it). The library's
    /// second section `[0xc000, 0xd000)` holds 0xc000, called by 0x8200.
    fn lib_graph() -> (Graph, Vec<Library>) {
        let mut g = Graph::default();
        g.functions.insert(0x1000, node(Source::Entry, &[0x8000]));
        g.functions.insert(0x8000, node(Source::Call, &[0x8400]));
        let mut ctor = node(Source::Call, &[]);
        ctor.data_refs.insert(0xa000);
        g.functions.insert(0x8400, ctor);
        g.functions.insert(0x8200, node(Source::DataPointer, &[0xc000]));
        g.functions.insert(0x8300, node(Source::DataPointer, &[]));
        g.functions.insert(0xc000, node(Source::Call, &[]));
        g.stored = set(&[0x8200, 0x8300]);
        g.stored_at = BTreeMap::from([(0xa000, 0x8200), (0xa004, 0x8300)]);
        let libs = vec![Library { name: "L".into(), ranges: vec![(0x8000, 0x9000), (0xc000, 0xd000)], data: vec![] }];
        (g, libs)
    }

    fn cut(g: &Graph, libs: &[Library], replaced: &[u32]) -> Cut {
        keep_libraries(g, &set(replaced), &set(&[]), &set(&[]), &[], libs)
    }

    #[test]
    fn private_vtables_can_point_across_sections_of_one_library() {
        let (mut g, mut libs) = lib_graph();
        g.stored.insert(0xc000);
        g.stored_at.insert(0xa008, 0xc000);
        assert!(cut(&g, &libs, &[0x8000]).audit[0].cut);
        libs[0].ranges.pop();
        libs.push(Library { name: "Other".into(), ranges: vec![(0xc000, 0xd000)], data: vec![] });
        assert!(!cut(&g, &libs, &[0x8000]).audit[1].cut);
    }

    #[test]
    fn a_private_method_can_also_appear_in_unreferenced_metadata() {
        let (mut g, libs) = lib_graph();
        g.stored_at.insert(0xd000, 0x8200);
        assert!(!cut(&g, &libs, &[0x8000]).audit[0].cut);
        g.blob_words.insert(0xd000);
        assert!(cut(&g, &libs, &[0x8000]).audit[0].cut);
        g.data_pointed.insert(0xd000);
        assert!(!cut(&g, &libs, &[0x8000]).audit[0].cut);
    }

    /// Every entry into the library from kept code is answered: the whole
    /// library is dropped, its vtable methods with it (they are roots to a
    /// plain walk).
    #[test]
    fn a_library_with_every_inbound_answered_is_dropped() {
        let (g, libs) = lib_graph();
        assert!(keep_in(&g, &set(&[0x8000]), &set(&[])).kept.contains(&0x8200));
        let c = cut(&g, &libs, &[0x8000]);
        assert_eq!(c.keep.kept, set(&[0x1000]));
        assert_eq!(c.keep.dropped.len(), 5);
        let a = &c.audit[0];
        assert!(a.cut && a.inbound.is_empty() && a.functions == 5 && a.bytes == 80, "{a:?}");
    }

    /// An operand of a kept function that equals an address inside a
    /// library function (not a function start) is a number: it enters
    /// nothing. One equal to a function start still does.
    #[test]
    fn an_operand_inside_a_cut_library_function_is_no_entry() {
        let (mut g, libs) = lib_graph();
        g.interior.insert(0x8408, 0x8400);
        g.functions.get_mut(&0x1000).unwrap().refs.insert(0x8408);
        let c = cut(&g, &libs, &[0x8000]);
        assert_eq!(c.keep.kept, set(&[0x1000]));
        assert!(c.audit[0].cut);
        g.functions.get_mut(&0x1000).unwrap().refs.insert(0x8400);
        let c = cut(&g, &libs, &[0x8000]);
        assert!(!c.audit[0].cut && c.keep.kept.contains(&0x8400));
    }

    /// A declared entry answers like a replaced one.
    #[test]
    fn a_declared_entry_is_answered() {
        let (g, libs) = lib_graph();
        let c = keep_libraries(&g, &set(&[]), &set(&[0x8000]), &set(&[]), &[], &libs);
        assert_eq!(c.keep.kept, set(&[0x1000]));
    }

    /// One unanswered entry keeps the whole library, and the audit names
    /// the entry and its caller.
    #[test]
    fn one_unanswered_entry_keeps_the_library() {
        let (mut g, libs) = lib_graph();
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x8400);
        let c = cut(&g, &libs, &[0x8000]);
        // Only the replaced entry itself goes; the library's other code stays.
        assert!(c.keep.dropped.keys().all(|&k| k == 0x8000), "{:?}", c.keep.dropped);
        assert!(c.keep.kept.contains(&0x8400) && c.keep.kept.contains(&0xc000) || c.keep.kept.contains(&0x8400), "{:?}", c.keep.kept);
        let a = &c.audit[0];
        assert!(!a.cut);
        assert_eq!(a.inbound, vec![Inbound { entry: 0x8400, why: Why::From { caller: 0x1000, at: 0x8400 } }]);
        assert!(report_libraries(&c.audit).contains("inbound\tL\t0x00008400\tedge\t0x00008400\t0x00001000"));
    }

    /// Answering that entry too cuts it.
    #[test]
    fn answering_the_last_entry_cuts_the_library() {
        let (mut g, libs) = lib_graph();
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x8400);
        let c = cut(&g, &libs, &[0x8000, 0x8400]);
        assert_eq!(c.keep.kept, set(&[0x1000]));
    }

    /// With the library cut, its vtable is no root, but a kept holder of it
    /// reaches its methods, and what they call in the library's other
    /// section. (A library that has a kept holder stays whole, so this is
    /// the walk the audit makes.)
    #[test]
    fn a_kept_holder_reaches_the_vtable() {
        let (mut g, libs) = lib_graph();
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x8400);
        let k = walk(&g, &set(&[0x8000]), &set(&[]), &[], &[&libs[0]]);
        assert_eq!(k.kept, set(&[0x1000, 0x8400, 0x8200, 0x8300, 0xc000]));
        assert!(matches!(k.why[&0x8200], Why::Held { caller: 0x8400, at: 0x8200 }));
        // Without a kept holder the vtable is dropped.
        let k = walk(&g, &set(&[0x8000, 0x8400]), &set(&[]), &[], &[&libs[0]]);
        assert_eq!(k.kept, set(&[0x1000]));
    }

    /// A table named from outside the library is not its own: its method
    /// is a root, and the audit says so.
    #[test]
    fn a_vtable_named_from_outside_is_an_inbound_entry() {
        let (mut g, libs) = lib_graph();
        let mut user = node(Source::Call, &[]);
        user.data_refs.insert(0xa000);
        g.functions.insert(0x2000, user);
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x2000);
        let c = cut(&g, &libs, &[0x8000]);
        assert!(c.keep.kept.contains(&0x8200) && c.keep.kept.contains(&0xc000));
        assert!(!c.audit[0].cut);
        assert!(c.audit[0].inbound.iter().any(|i| i.entry == 0x8200 && matches!(i.why, Why::Stored { .. })));
        // A data word pointing at the table does the same.
        let (mut g, libs) = lib_graph();
        g.data_pointed.insert(0xa000);
        assert!(!cut(&g, &libs, &[0x8000]).audit[0].cut);
    }

    /// A table nothing names stays a root: it may be held by what the
    /// analysis could not see.
    #[test]
    fn an_unheld_table_stays_a_root() {
        let (mut g, libs) = lib_graph();
        g.functions.get_mut(&0x8400).unwrap().data_refs.clear();
        assert!(!cut(&g, &libs, &[0x8000]).audit[0].cut);
    }

    /// A library is kept when kept code calls it; another, called by
    /// nobody, is still dropped.
    #[test]
    fn libraries_are_cut_one_at_a_time() {
        let (mut g, mut libs) = lib_graph();
        g.functions.insert(0x20000, node(Source::GapScan, &[]));
        g.functions.insert(0x20100, node(Source::Call, &[]));
        g.functions.get_mut(&0x20000).unwrap().targets.insert(0x20100);
        libs.push(Library { name: "M".into(), ranges: vec![(0x20000, 0x21000)], data: vec![] });
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x8400);
        let c = cut(&g, &libs, &[0x8000]);
        assert!(!c.audit[0].cut && c.audit[1].cut);
        assert!(c.keep.dropped.contains_key(&0x20000) && c.keep.dropped.contains_key(&0x20100));
    }

    /// A kept library's call into another keeps that one too.
    #[test]
    fn a_kept_library_keeps_what_it_calls() {
        let (mut g, mut libs) = lib_graph();
        g.functions.insert(0x20000, node(Source::Call, &[]));
        g.functions.get_mut(&0x8300).unwrap().targets.insert(0x20000);
        libs.push(Library { name: "M".into(), ranges: vec![(0x20000, 0x21000)], data: vec![] });
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x8400);
        let c = cut(&g, &libs, &[0x8000]);
        assert!(!c.audit[0].cut && !c.audit[1].cut);
        assert_eq!(c.audit[1].inbound[0].entry, 0x20000);
    }

    /// Library `[0x8000, 0x9000)` with its own data section
    /// `[0xb000, 0xb100)`. The entry 0x1000 calls 0x8000; 0x8200 is a
    /// blitter only a word at 0xb010, in a gap-ridden table of that
    /// section, names.
    fn lib_data_graph() -> (Graph, Vec<Library>) {
        let mut g = Graph::default();
        g.functions.insert(0x1000, node(Source::Entry, &[0x8000]));
        g.functions.insert(0x8000, node(Source::Call, &[]));
        g.functions.insert(0x8200, node(Source::DataPointer, &[]));
        g.stored = set(&[0x8200]);
        g.stored_at = BTreeMap::from([(0xb010, 0x8200)]);
        let libs = vec![Library { name: "L".into(), ranges: vec![(0x8000, 0x9000)], data: vec![(0xb000, 0xb100)] }];
        (g, libs)
    }

    /// A word in the library's own data section is its own pointer: nothing
    /// outside names the section, so the library is dropped whole.
    #[test]
    fn a_pointer_in_the_librarys_own_data_is_no_root() {
        let (g, libs) = lib_data_graph();
        let c = cut(&g, &libs, &[0x8000]);
        assert!(c.audit[0].cut, "{:?}", c.audit[0]);
        assert_eq!(c.keep.kept, set(&[0x1000]));
    }

    /// Code outside the library that names the section, or data outside it
    /// that points in, makes the words shared: the library stays.
    #[test]
    fn a_shared_data_section_keeps_its_pointers_roots() {
        let (mut g, libs) = lib_data_graph();
        let mut user = node(Source::Call, &[]);
        user.data_addrs.insert(0xb000);
        g.functions.insert(0x2000, user);
        g.functions.get_mut(&0x1000).unwrap().targets.insert(0x2000);
        let c = cut(&g, &libs, &[0x8000]);
        assert!(!c.audit[0].cut);
        assert!(c.audit[0].inbound.iter().any(|i| i.entry == 0x8200 && matches!(i.why, Why::Stored { .. })));
        let (mut g, libs) = lib_data_graph();
        g.data_pointers.push((0xc000, 0xb010));
        assert!(!cut(&g, &libs, &[0x8000]).audit[0].cut);
    }

    /// A code address found only in a metadata section is no root of a cut
    /// library.
    #[test]
    fn a_blob_word_is_no_root_of_a_cut_library() {
        let (mut g, mut libs) = lib_data_graph();
        libs[0].data.clear();
        assert!(!cut(&g, &libs, &[0x8000]).audit[0].cut);
        g.blob_only.insert(0x8200);
        assert!(cut(&g, &libs, &[0x8000]).audit[0].cut);
    }

    /// The same graph gives the same cut and audit.
    #[test]
    fn deterministic_cuts() {
        let (g, libs) = lib_graph();
        assert_eq!(cut(&g, &libs, &[0x8000]), cut(&g, &libs, &[0x8000]));
    }
}
