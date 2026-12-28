use crate::{Catalog, Datum, Expression, Global, Node, Reference, Result, Script, invalid, wire::word};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Seek},
};

/// Maximum bytes before a token's terminating NUL (host resource policy).
pub const MAX_TOKEN_BYTES: usize = 4096;
/// Syntax slots retail's node array covers: `0x20a700` sizes its occupancy
/// bitmap for `0x9000` slots ([`crate::vm::VmLimits::RETAIL`]).
pub const RETAIL_NODES: usize = 0x9000;
/// Most syntax slots a scenario may hold: a node is the low 16 bits of its
/// datum, the tag's own encoding. A scenario above [`RETAIL_NODES`] gets a
/// larger bitmap from the runtime (`engine::hs_syntax`). Slot `0xffff` is
/// left out: with salt `0xffff` its datum would be none.
pub const MAX_NODES: usize = 0xffff;
pub const MAX_DEFINITIONS: usize = 0x7fff;
/// Host limit, not a recovered engine reference-array capacity.
pub const MAX_REFERENCES: usize = 0x10000;
pub const MAX_STRING_BYTES: usize = 64 * 1024 * 1024;

/// Decoded cache tables. Free node slots and uninterpreted words are retained.
#[derive(Debug, Clone)]
pub struct Scenario {
    pub(crate) nodes: Vec<Node>,
    pub(crate) strings: Vec<u8>,
    pub(crate) scripts: Vec<Script>,
    pub(crate) globals: Vec<Global>,
    pub(crate) references: Vec<Reference>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Validation {
    pub slots: usize,
    pub live_nodes: usize,
    pub free_slots: usize,
    pub builtin_calls: usize,
    pub script_calls: usize,
    pub rooted_nodes: usize,
    pub unrooted_live_nodes: usize,
}

impl Scenario {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    pub fn strings(&self) -> &[u8] {
        &self.strings
    }
    pub fn scripts(&self) -> &[Script] {
        &self.scripts
    }
    pub fn globals(&self) -> &[Global] {
        &self.globals
    }
    pub fn references(&self) -> &[Reference] {
        &self.references
    }
    pub fn script(&self, name: &str) -> Result<&Script> {
        let mut matches = self.scripts.iter().filter(|s| s.name().ok() == Some(name));
        let result = matches.next().ok_or_else(|| invalid("script not found"))?;
        if matches.next().is_some() {
            return Err(invalid("ambiguous script name"));
        }
        Ok(result)
    }

    /// Read the root scenario's table descriptors and follow them within
    /// ordinary map metadata. A map writer can append a table beyond the
    /// indexed scenario payload without moving the root. References still
    /// resolve through the map's salted tag index and group ancestry.
    pub fn read<R: Read + Seek>(map: &mut map::Map<R>) -> Result<Self> {
        let loc = map
            .scenario()
            .ok_or_else(|| invalid("map has no scenario"))?
            .location
            .ok_or(map::Error::NoTagData)?;
        if loc.size < HS_HEADER_SIZE {
            return Err(invalid("scenario header is truncated"));
        }
        let header = map.read_file_range(loc.file_offset()?, HS_HEADER_SIZE.into())?;
        let [nodes, strings, scripts, globals, references] = tables(&header, |field, stride| {
            let (address, len) = table_span(&header, field, stride)?;
            let offset = if len == 0 { 0 } else { map.file_offset(address, len)? };
            Ok((offset, len))
        })?;
        // Every count and span is valid before any table is allocated.
        let mut read = |(offset, len): (u64, u32)| map.read_file_range(offset, len.into());
        let scenario = Self::decode_tables(
            &read(nodes)?,
            read(strings)?,
            &read(scripts)?,
            &read(globals)?,
            &read(references)?,
        )?;
        for reference in &scenario.references {
            if reference.id == map::TagId::NULL {
                continue;
            }
            let tag = map.tag(reference.id)?;
            if tag.group != reference.group
                && !map.groups().iter().any(|g| {
                    g.class == tag.group
                        && (g.parent == Some(reference.group)
                            || g.grandparent == Some(reference.group))
                })
            {
                return Err(invalid(format!(
                    "script reference {} has incompatible tag class",
                    reference.id
                )));
            }
        }
        Ok(scenario)
    }

    /// The scenario payload's guest address and its table header (the
    /// first `0x240` bytes), as [`Self::read`] reads them: what
    /// [`crate::table_writes::writes`] diffs against.
    pub fn read_header<R: Read + Seek>(map: &mut map::Map<R>) -> Result<(u32, Vec<u8>)> {
        let loc = map
            .scenario()
            .ok_or_else(|| invalid("map has no scenario"))?
            .location
            .ok_or(map::Error::NoTagData)?;
        if loc.size < HS_HEADER_SIZE {
            return Err(invalid("scenario header is truncated"));
        }
        let header = map.read_file_range(loc.file_offset()?, HS_HEADER_SIZE.into())?;
        Ok((loc.address, header))
    }

    /// Read the tables of the scenario whose payload starts at guest
    /// address `base`, in a running game: `read` gives `len` bytes at a
    /// guest address. The descriptors and limits are [`Self::read`]'s; the
    /// references are not resolved against a map's tag index.
    pub fn read_memory(
        base: u32,
        read: &dyn Fn(u32, usize) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        let header = read(base, HS_HEADER_SIZE as usize)?;
        let [nodes, strings, scripts, globals, references] = tables(&header, |field, stride| {
            let (address, len) = table_span(&header, field, stride)?;
            let bytes = if len == 0 { Vec::new() } else { read(address, len as usize)? };
            Ok(bytes)
        })?;
        Self::decode_tables(&nodes, strings, &scripts, &globals, &references)
    }

    /// Decode a complete scnr payload, with its guest virtual base. Every
    /// nonempty table must be within that payload, not just somewhere in a map.
    pub fn decode(bytes: &[u8], base: u32) -> Result<Self> {
        let [nodes, strings, scripts, globals, references] =
            tables(bytes, |field, stride| table(bytes, base, field, stride))?;
        Self::decode_tables(nodes, strings.to_vec(), scripts, globals, references)
    }

    /// The tables from their bytes, as [`Self::table_bytes`] gives them: a
    /// builder's tag has each in a block of its own. A reference's datum
    /// may still be unwritten.
    pub fn from_tables(
        nodes: &[u8],
        strings: Vec<u8>,
        scripts: &[u8],
        globals: &[u8],
        references: &[u8],
    ) -> Result<Self> {
        Self::decode_tables(nodes, strings, scripts, globals, references)
    }

    /// The tables with script `caller` calling script `called` once its own
    /// body is done: the body and the call go in a `begin`. Both return
    /// nothing, and the caller is one that ends (startup, dormant or
    /// static).
    pub fn calling_after(&self, caller: &str, called: &str) -> Result<Self> {
        const VOID: u16 = 4;
        const FUNCTION_NAME: u16 = 2;
        const BEGIN: u16 = 0;
        let index_of = |name: &str| {
            let mut found = (self.scripts.iter().enumerate())
                .filter(|(_, s)| s.name().is_ok_and(|n| n.eq_ignore_ascii_case(name)));
            match (found.next(), found.next()) {
                (Some((i, _)), None) => Ok(i),
                (None, _) => Err(invalid(format!("no script is named {name}"))),
                (Some(_), Some(_)) => Err(invalid(format!("more than one script is named {name}"))),
            }
        };
        let (caller, called) = (index_of(caller)?, index_of(called)?);
        let (outer, inner) = (&self.scripts[caller], &self.scripts[called]);
        if caller == called {
            return Err(invalid("a script can't call itself after its end"));
        }
        if outer.return_type != VOID || inner.return_type != VOID {
            return Err(invalid(
                "a script that returns something can't call another after its end",
            ));
        }
        // Startup, dormant and static.
        if !matches!(outer.kind, 0 | 1 | 3) {
            return Err(invalid(
                "only a startup, dormant or static script has an end",
            ));
        }

        let mut out = self.clone();
        let mut token = |text: &str| {
            let at = out.strings.len() as u32;
            out.strings.extend_from_slice(text.as_bytes());
            out.strings.push(0);
            at
        };
        let begin_name = token("begin");
        let called_name = token(inner.name()?);
        let [begin, begin_head, call, call_head] = out.room()?;
        let body = outer.root;
        let mut put =
            |at: Datum, opcode: u16, value_type: u16, flags: u16, next, string_offset, data| {
                out.nodes[at.slot()] = Node {
                    salt: at.salt(),
                    opcode,
                    value_type,
                    flags,
                    next,
                    string_offset,
                    data,
                };
            };
        let index = called as u16;
        put(begin, BEGIN, VOID, 8, Datum::NULL, u32::MAX, begin_head.0);
        put(begin_head, BEGIN, FUNCTION_NAME, 9, body, begin_name, 0);
        put(call, index, VOID, 10, Datum::NULL, u32::MAX, call_head.0);
        put(
            call_head,
            index,
            FUNCTION_NAME,
            9,
            Datum::NULL,
            called_name,
            0,
        );
        out.nodes[body.slot()].next = call;
        out.scripts[caller].root = begin;
        out.validate_graph()?;
        Ok(out)
    }

    /// Room for `N` more nodes: free slots first, then new ones at the end.
    /// Their handles; the slots are the caller's to fill.
    fn room<const N: usize>(&mut self) -> Result<[Datum; N]> {
        let mut salt = self.nodes.iter().map(|n| n.salt).max().unwrap_or(0);
        let held = self.nodes.len();
        let mut free = (0..held).filter(|&i| !self.nodes[i].live()).chain(held..);
        let datums = [(); N].map(|()| {
            let slot = free.next().unwrap_or(usize::MAX);
            salt = salt.wrapping_add(1) | 0x8000;
            (
                slot,
                Datum((u32::from(salt) << 16) | (slot as u32 & 0xffff)),
            )
        });
        let slots = datums.iter().map(|(slot, _)| slot + 1).max().unwrap_or(0);
        if slots > RETAIL_NODES.max(held) {
            return Err(invalid(format!(
                "the scripts need more than {RETAIL_NODES} nodes"
            )));
        }
        if slots > held {
            self.nodes.resize(slots, Node::decode(&[0; Node::SIZE])?);
        }
        Ok(datums.map(|(_, d)| d))
    }

    /// The tables with `(cinematic_subtitle NAME SECONDS)` run just before
    /// each of `calls`, the handles of calls. Where a call was there is a
    /// `begin` of the subtitle and then the call, so it still answers what
    /// the call does (`(sleep (ai_play_line ..))`). The string's own number
    /// is 0, for whoever writes the map to fill in, as [`crate::compile`]
    /// leaves one it is given no number for.
    pub fn with_subtitle(&self, calls: &[Datum], name: &str, seconds: f32) -> Result<Self> {
        use crate::type_names::STRING_ID;
        const VOID: u16 = 4;
        const REAL: u16 = 6;
        const FUNCTION_NAME: u16 = 2;
        const BEGIN: u16 = 0;
        const SUBTITLE: u16 = 563;
        let mut out = self.clone();
        let mut token = |text: &str| {
            let at = out.strings.len() as u32;
            out.strings.extend_from_slice(text.as_bytes());
            out.strings.push(0);
            at
        };
        let [begin_name, subtitle_name, string_name] = ["begin", "cinematic_subtitle", name].map(&mut token);
        for &at in calls {
            let was = *out.node(at)?;
            if was.atom() {
                return Err(invalid("a subtitle goes with a call"));
            }
            let [begin_head, subtitle, subtitle_head, string, time, call] = out.room()?;
            let mut put = |at: Datum, opcode, value_type, flags, next, string_offset, data| {
                out.nodes[at.slot()] = Node {
                    salt: at.salt(),
                    opcode,
                    value_type,
                    flags,
                    next,
                    string_offset,
                    data,
                };
            };
            put(at, BEGIN, was.value_type, 8, was.next, u32::MAX, begin_head.0);
            put(begin_head, BEGIN, FUNCTION_NAME, 9, subtitle, begin_name, 0);
            put(subtitle, SUBTITLE, VOID, 8, call, u32::MAX, subtitle_head.0);
            put(subtitle_head, SUBTITLE, FUNCTION_NAME, 9, string, subtitle_name, 0);
            put(string, STRING_ID, STRING_ID, 9, time, string_name, 0);
            put(time, REAL, REAL, 9, Datum::NULL, u32::MAX, seconds.to_bits());
            put(call, was.opcode, was.value_type, was.flags, Datum::NULL, was.string_offset, was.data);
        }
        out.validate_graph()?;
        Ok(out)
    }

    /// The tables with every subtitle `name` the scripts show lasting
    /// `seconds`, and how many calls show it. One whose time isn't a plain
    /// number keeps it, and counts.
    pub fn with_subtitle_time(&self, name: &str, seconds: f32) -> Result<(Self, usize)> {
        const REAL: u16 = 6;
        let mut out = self.clone();
        let mut shown = 0;
        for at in self.reachable(self.roots())? {
            if self.node(at)?.atom() {
                continue;
            }
            let Expression::Call { name: "cinematic_subtitle", children, .. } = self.expression(at)? else {
                continue;
            };
            let [string, time] = children.collect::<Result<Vec<_>>>()?[..] else {
                continue;
            };
            if self.word_of(string)?.is_none_or(|w| !w.eq_ignore_ascii_case(name)) {
                continue;
            }
            shown += 1;
            let node = &mut out.nodes[time.slot()];
            if node.atom() && !node.global() && node.opcode == REAL {
                node.data = seconds.to_bits();
            }
        }
        Ok((out, shown))
    }

    /// The word a literal is spelled with: a tag's path, a string's name.
    /// None for a call, a global or a number.
    pub fn word_of(&self, at: Datum) -> Result<Option<&str>> {
        let n = self.node(at)?;
        if !n.atom() || n.global() || n.opcode < crate::type_names::STRING_ID {
            return Ok(None);
        }
        self.string(n.string_offset).map(Some)
    }

    fn decode_tables(
        nodes: &[u8],
        strings: Vec<u8>,
        scripts: &[u8],
        globals: &[u8],
        references: &[u8],
    ) -> Result<Self> {
        let scenario = Self {
            nodes: nodes
                .as_chunks::<{ Node::SIZE }>()
                .0
                .iter()
                .map(|b| Node::decode(b))
                .collect::<Result<_>>()?,
            strings,
            scripts: scripts
                .as_chunks::<{ Script::SIZE }>()
                .0
                .iter()
                .map(|b| Script::decode(b))
                .collect::<Result<_>>()?,
            globals: globals
                .as_chunks::<{ Global::SIZE }>()
                .0
                .iter()
                .map(|b| Global::decode(b))
                .collect::<Result<_>>()?,
            references: references
                .as_chunks::<{ Reference::SIZE }>()
                .0
                .iter()
                .map(|b| Reference::decode(b))
                .collect::<Result<_>>()?,
        };
        scenario.validate_graph()?;
        Ok(scenario)
    }

    pub fn node(&self, datum: Datum) -> Result<&Node> {
        let node = self
            .nodes
            .get(datum.slot())
            .ok_or_else(|| invalid(format!("node {:#010x} is out of bounds", datum.0)))?;
        if datum == Datum::NULL || !node.live() || node.salt != datum.salt() {
            return Err(invalid(format!("stale/free node datum {:#010x}", datum.0)));
        }
        Ok(node)
    }
    pub fn string_bytes(&self, offset: u32) -> Result<&[u8]> {
        let rest = self
            .strings
            .get(offset as usize..)
            .ok_or_else(|| invalid(format!("string offset {offset:#x} is out of bounds")))?;
        let end = rest
            .iter()
            .take(MAX_TOKEN_BYTES + 1)
            .position(|&b| b == 0)
            .ok_or_else(|| invalid("unterminated script string or token exceeds 4096 bytes"))?;
        Ok(&rest[..end])
    }
    pub fn string(&self, offset: u32) -> Result<&str> {
        std::str::from_utf8(self.string_bytes(offset)?)
            .map_err(|_| invalid("non-UTF-8 script symbol"))
    }

    /// Change the source spelling of symbolic atoms without changing their
    /// compiled values, other atoms that share their spelling, or their slots.
    pub fn with_symbol_spellings(&self, spellings: &BTreeMap<Datum, String>) -> Result<Self> {
        let mut out = self.clone();
        let mut offsets = BTreeMap::new();
        let mut at = 0;
        for token in self.strings.split_inclusive(|&byte| byte == 0) {
            if let Some(text) = token.strip_suffix(&[0]) {
                offsets.entry(text).or_insert(at as u32);
            }
            at += token.len();
        }
        for (&datum, spelling) in spellings {
            let node = self.node(datum)?;
            let Some(was) = self.word_of(datum)? else {
                return Err(invalid("only a symbolic atom can be given a new spelling"));
            };
            if was == spelling {
                continue;
            }
            let bytes = spelling.as_bytes();
            if bytes.is_empty() || bytes.len() > MAX_TOKEN_BYTES || bytes.contains(&0) {
                return Err(invalid("invalid script symbol spelling"));
            }
            let offset = if let Some(&offset) = offsets.get(bytes) {
                offset
            } else {
                if out.strings.len() + bytes.len() + 1 > MAX_STRING_BYTES {
                    return Err(invalid("the script string table is full"));
                }
                let offset = out.strings.len() as u32;
                out.strings.extend_from_slice(bytes);
                out.strings.push(0);
                offsets.insert(bytes, offset);
                offset
            };
            out.nodes[datum.slot()].string_offset = offset;
            debug_assert_eq!(node.data, out.nodes[datum.slot()].data);
        }
        Ok(out)
    }

    pub fn roots(&self) -> impl Iterator<Item = Datum> + '_ {
        self.globals
            .iter()
            .map(|g| g.root)
            .chain(self.scripts.iter().map(|s| s.root))
    }

    /// Full graph validation, including unreachable live slots. Iterative DFS
    /// rejects child/sibling cycles without risking the host call stack.
    pub fn validate_graph(&self) -> Result<()> {
        for root in self.roots() {
            if self.node(root)?.next != Datum::NULL {
                return Err(invalid("definition root has a sibling"));
            }
        }
        for (i, n) in self.nodes.iter().enumerate().filter(|(_, n)| n.live()) {
            if !matches!(n.flags & !8, 0 | 1 | 2 | 5) {
                return Err(invalid(format!(
                    "node {i}: unsupported flags {:#x}",
                    n.flags
                )));
            }
            if n.next != Datum::NULL {
                self.node(n.next)?;
            }
            if !n.atom() {
                let head = self.node(Datum(n.data))?;
                if !head.atom() || head.global() || head.value_type != 2 || head.opcode != n.opcode
                {
                    return Err(invalid(format!("node {i}: invalid function-name child")));
                }
            }
        }
        let mut color = vec![0u8; self.nodes.len()];
        for i in 0..self.nodes.len() {
            if !self.nodes[i].live() || color[i] == 2 {
                continue;
            }
            let mut stack = vec![(i, false)];
            while let Some((i, exit)) = stack.pop() {
                if exit {
                    color[i] = 2;
                    continue;
                }
                match color[i] {
                    1 => return Err(invalid(format!("syntax cycle at slot {i}"))),
                    2 => continue,
                    _ => color[i] = 1,
                }
                stack.push((i, true));
                let n = self.nodes[i];
                if n.next != Datum::NULL {
                    stack.push((n.next.slot(), false));
                }
                if !n.atom() {
                    stack.push((Datum(n.data).slot(), false));
                }
            }
        }
        Ok(())
    }

    /// All nodes reached structurally from roots; also follows script calls.
    /// This is conservative static reachability, not a runtime execution trace.
    pub fn reachable(&self, roots: impl IntoIterator<Item = Datum>) -> Result<BTreeSet<Datum>> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<_> = roots.into_iter().collect();
        while let Some(datum) = stack.pop() {
            if datum == Datum::NULL || !seen.insert(datum) {
                continue;
            }
            let n = self.node(datum)?;
            stack.push(n.next);
            if !n.atom() {
                stack.push(Datum(n.data));
            }
            if n.script_call() {
                let script = self
                    .scripts
                    .get(n.opcode as usize)
                    .ok_or_else(|| invalid("invalid script call index"))?;
                stack.push(script.root);
            }
        }
        Ok(seen)
    }

    /// Only a registered name on a claimed slot changes the signature.
    /// A bad marker on such a call is an error even without full validation.
    pub(crate) fn marked_operation(
        &self,
        index: usize,
        slot: u16,
        head: &Node,
    ) -> Result<Option<crate::marked::MarkedOperation>> {
        let Some(marked) = crate::marked::find(self.string(head.string_offset)?)
            .filter(|marked| marked.claims_slot(slot))
        else {
            return Ok(None);
        };
        marked.operation(head.data)
            .filter(|op| op.slot == slot)
            .map(Some)
            .ok_or_else(|| invalid(format!("node {index}: unknown marked operation")))
    }

    pub fn builtin_names(&self) -> Result<BTreeMap<u16, String>> {
        let mut names = BTreeMap::new();
        for n in self
            .nodes
            .iter()
            .filter(|n| n.live() && !n.atom() && !n.script_call())
        {
            let head = self.node(Datum(n.data))?;
            let name = self.string(head.string_offset)?;
            if name.is_empty() {
                return Err(invalid("empty builtin name"));
            }
            if crate::marked::find(name).is_some_and(|marked| {
                marked.operation(head.data).is_some_and(|operation| operation.slot == n.opcode)
            }) {
                // A converted operation names its dispatch protocol. The
                // unmarked retail call supplies the descriptor's name.
                continue;
            }
            let name = if n.opcode == 312 && name == "units_set_desired_flashlight_state" {
                "ai_braindead_by_unit"
            } else {
                name
            };
            if names
                .insert(n.opcode, name.to_owned())
                .is_some_and(|old| old != name)
            {
                return Err(invalid(format!(
                    "conflicting name for builtin {}",
                    n.opcode
                )));
            }
        }
        Ok(names)
    }

    pub fn reached_builtins(
        &self,
        roots: impl IntoIterator<Item = Datum>,
    ) -> Result<BTreeSet<u16>> {
        Ok(self
            .reachable(roots)?
            .iter()
            .filter_map(|d| {
                let n = &self.nodes[d.slot()];
                (!n.atom() && !n.script_call()).then_some(n.opcode)
            })
            .collect())
    }

    pub fn validate(&self, catalog: &Catalog) -> Result<Validation> {
        self.validate_graph()?;
        for s in &self.scripts {
            if s.kind as usize >= catalog.script_kinds.len() {
                return Err(invalid("invalid script kind"));
            }
            catalog.type_name(s.return_type)?;
        }
        for g in &self.globals {
            catalog.type_name(g.value_type)?;
        }
        let mut stats = Validation {
            slots: self.nodes.len(),
            ..Validation::default()
        };
        for (i, n) in self.nodes.iter().enumerate() {
            if !n.live() {
                stats.free_slots += 1;
                continue;
            }
            stats.live_nodes += 1;
            catalog.type_name(n.value_type)?;
            if !n.atom() {
                if n.script_call() {
                    let s = self
                        .scripts
                        .get(n.opcode as usize)
                        .ok_or_else(|| invalid(format!("node {i}: script index out of bounds")))?;
                    if self.string(self.node(Datum(n.data))?.string_offset)? != s.name()? {
                        return Err(invalid(format!(
                            "node {i}: script call name/index mismatch"
                        )));
                    }
                    stats.script_calls += 1;
                } else {
                    let function = catalog.function(n.opcode)?;
                    if function.flags & 2 == 0 {
                        let head = self.node(Datum(n.data))?;
                        let mut argument = head.next;
                        let parameters = self.marked_operation(i, n.opcode, head)?
                            .map_or(function.parameters(), |op| op.parameters);
                        for &expected in parameters {
                            let actual = self.node(argument)?;
                            if actual.value_type != expected {
                                return Err(invalid(format!(
                                    "node {i}: builtin argument type mismatch"
                                )));
                            }
                            argument = actual.next;
                        }
                        if argument != Datum::NULL {
                            return Err(invalid(format!("node {i}: builtin arity mismatch")));
                        }
                    }
                    stats.builtin_calls += 1;
                }
            } else if n.global() {
                let index = crate::expression::global_word(n.data)?;
                if index & 0x8000 != 0 {
                    if (index & 0x7fff) as usize >= catalog.external_global_types.len() {
                        return Err(invalid(format!(
                            "node {i}: external global index out of bounds"
                        )));
                    }
                } else {
                    let g = self
                        .globals
                        .get(index as usize)
                        .ok_or_else(|| invalid(format!("node {i}: global index out of bounds")))?;
                    if self.string(n.string_offset)? != g.name()? {
                        return Err(invalid("global name/index mismatch"));
                    }
                }
                self.string(n.string_offset)?;
            } else {
                if n.value_type != 2 {
                    catalog.type_name(n.opcode)?;
                }
                self.literal(n)?; // Same source-type dispatch as the typed view and renderer.
            }
        }
        self.builtin_names()?;
        stats.rooted_nodes = self.reachable(self.roots())?.len();
        stats.unrooted_live_nodes = stats.live_nodes - stats.rooted_nodes;
        Ok(stats)
    }

    /// The five tables as the map holds them: the header field of each
    /// (`0x238` nodes, `0x1b0` string data, `0x1b8` scripts, `0x1c0`
    /// globals, `0x1c8` tag references), its element size (1 for the
    /// string data), and every byte.
    pub fn table_bytes(&self) -> [(usize, usize, Vec<u8>); 5] {
        [
            (
                0x238,
                Node::SIZE,
                self.nodes.iter().flat_map(|n| n.encode()).collect(),
            ),
            (0x1b0, 1, self.strings.clone()),
            (
                0x1b8,
                Script::SIZE,
                self.scripts.iter().flat_map(|s| s.encode()).collect(),
            ),
            (
                0x1c0,
                Global::SIZE,
                self.globals.iter().flat_map(|g| g.encode()).collect(),
            ),
            (
                0x1c8,
                Reference::SIZE,
                self.references.iter().flat_map(|r| r.encode()).collect(),
            ),
        ]
    }

    /// The tables written out and read back: the graph passes
    /// [`Self::validate_graph`] as the reader checks it, and every table
    /// encodes to the bytes it was read from (the codec's symmetry).
    pub fn verify_written(&self) -> Result<()> {
        let [nodes, strings, scripts, globals, references] = self.table_bytes();
        let back = Self::decode_tables(
            &nodes.2,
            strings.2.clone(),
            &scripts.2,
            &globals.2,
            &references.2,
        )?;
        for (a, b) in self.table_bytes().iter().zip(back.table_bytes().iter()) {
            if a.2 != b.2 {
                return Err(invalid(format!("table +{:#x} failed codec symmetry", a.0)));
            }
        }
        Ok(())
    }

    /// Exact byte comparison for every retained table, including dead slots,
    /// reserved words and name padding. Does not rewrite/relocate a cache.
    pub fn verify_codec_symmetry(&self, bytes: &[u8], base: u32) -> Result<()> {
        if bytes.len() < HS_HEADER_SIZE as usize {
            return Err(invalid("scenario header is truncated"));
        }
        let checks = [
            (
                0x238,
                Node::SIZE,
                self.nodes
                    .iter()
                    .flat_map(|n| n.encode())
                    .collect::<Vec<_>>(),
            ),
            (
                0x1b8,
                Script::SIZE,
                self.scripts.iter().flat_map(|s| s.encode()).collect(),
            ),
            (
                0x1c0,
                Global::SIZE,
                self.globals.iter().flat_map(|g| g.encode()).collect(),
            ),
            (
                0x1c8,
                Reference::SIZE,
                self.references.iter().flat_map(|r| r.encode()).collect(),
            ),
        ];
        for (offset, stride, encoded) in checks {
            if table(bytes, base, offset, stride)? != encoded {
                return Err(invalid(format!("table +{offset:#x} failed codec symmetry")));
            }
        }
        if table(bytes, base, 0x1b0, 1)? != self.strings {
            return Err(invalid("string data failed codec symmetry"));
        }
        Ok(())
    }
}

pub(crate) const HS_HEADER_SIZE: u32 = 0x240;

/// Preflight every descriptor before allocating tables or decoding records.
fn tables<T>(
    header: &[u8],
    mut locate: impl FnMut(usize, usize) -> Result<T>,
) -> Result<[T; 5]> {
    if header.len() < HS_HEADER_SIZE as usize {
        return Err(invalid("scenario header is truncated"));
    }
    if word(header, 0x1a8) != 0 {
        return Err(invalid("legacy syntax-data blob is unsupported; retail uses +0x238"));
    }
    Ok([
        locate(0x238, Node::SIZE)?,
        locate(0x1b0, 1)?,
        locate(0x1b8, Script::SIZE)?,
        locate(0x1c0, Global::SIZE)?,
        locate(0x1c8, Reference::SIZE)?,
    ])
}

/// Guest address and byte length. An empty table ignores its address.
fn table_span(bytes: &[u8], field: usize, stride: usize) -> Result<(u32, u32)> {
    let count = word(bytes, field) as usize;
    let limit = match field {
        0x238 => MAX_NODES,
        0x1b0 => MAX_STRING_BYTES,
        0x1b8 | 0x1c0 => MAX_DEFINITIONS,
        0x1c8 => MAX_REFERENCES,
        _ => return Err(invalid("unknown script table")),
    };
    if count > limit {
        return Err(invalid(format!(
            "table +{field:#x} count {count} exceeds limit {limit}"
        )));
    }
    if count == 0 {
        return Ok((0, 0));
    }
    let address = word(bytes, field + 4);
    if address & 3 != 0 {
        return Err(invalid(format!("table +{field:#x} is unaligned")));
    }
    let len = count
        .checked_mul(stride)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| invalid("table length overflow"))?;
    Ok((address, len))
}

fn table(bytes: &[u8], base: u32, field: usize, stride: usize) -> Result<&[u8]> {
    let (address, len) = table_span(bytes, field, stride)?;
    if len == 0 {
        return Ok(&[]);
    }
    let offset = address
        .checked_sub(base)
        .ok_or_else(|| invalid("table precedes scenario"))? as usize;
    let end = offset
        .checked_add(len as usize)
        .ok_or_else(|| invalid("table end overflow"))?;
    bytes
        .get(offset..end)
        .ok_or_else(|| invalid(format!("table +{field:#x} exceeds scenario payload")))
}
