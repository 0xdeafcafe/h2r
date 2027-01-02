//! The generated source to Halo 2's script tables, and those into the
//! scenario.

use h1_store::Refs;
use hs::{MAX_NODES, Message, Options, Scenario};
use map::build::Block;

use crate::blocks::at;
use crate::halo2::{Halo2, ty};
use crate::losses::Losses;
use crate::names::Names;
use crate::script::Definition;
use crate::{Result, invalid};

/// Compiles the definitions together. One the compiler refuses is left with
/// nothing in it, so that the others still compile, and is a loss.
pub fn compile(definitions: &[Definition], names: &Names, halo2: &Halo2, losses: &mut Losses) -> Result<Scenario> {
    let empty = Scenario::from_tables(&[], Vec::new(), &[], &[], &[]).map_err(|e| invalid(e.to_string()))?;
    let resolve = |_: u16, ty: &str, token: &[u8]| names.value(ty, std::str::from_utf8(token).ok()?);
    let options = Options {
        naming: Some(&halo2.naming),
        node_limit: Some(MAX_NODES),
        resolve: Some(&resolve),
        externals: Some(&halo2.externals),
        ..Options::default()
    };
    let mut refused = vec![false; definitions.len()];
    loop {
        let mut source = String::new();
        let mut ends = Vec::with_capacity(definitions.len());
        for (d, &no) in definitions.iter().zip(&refused) {
            source.push_str(if no { &d.without } else { &d.text });
            ends.push(source.len());
        }
        let messages = match hs::compile(&empty, &halo2.catalog, &source, &options) {
            Ok(done) => return Ok(done.scenario),
            Err(messages) => messages,
        };
        let before = refused.clone();
        for m in &messages {
            let i = ends.partition_point(|&end| end <= m.start);
            // A limit, or a fault in one emptied already, is the whole's.
            if whole(m) || refused.get(i) != Some(&false) {
                continue;
            }
            refused[i] = true;
            let d = &definitions[i];
            losses.add(format!("scripts: {} `{}` is left empty: {}", d.kind.unwrap_or("global"), d.name, m.text));
        }
        if refused == before {
            let first = messages.first().map(ToString::to_string).unwrap_or_default();
            return Err(invalid(format!("the scripts do not compile: {first}")));
        }
    }
}

fn whole(m: &Message) -> bool {
    matches!(m.code, "nodes.limit" | "strings.limit" | "compile.check" | "def.count")
}

/// What the compiled scripts would ask of the engine that it can not do.
pub fn check(scripts: &Scenario, halo2: &Halo2, losses: &mut Losses) -> Result<()> {
    let faults = scripts.unrunnable(&halo2.catalog).map_err(|e| invalid(format!("the compiled scripts: {e}")))?;
    for fault in faults {
        losses.add(format!("scripts: {}", fault.what));
    }
    Ok(())
}

/// Free nodes after a mission's own, so that a person or a tool can run a
/// line of script in a level whose scripts fill the table.
const SPARE_NODES: usize = 64;

/// Writes the tables over the scenario's own. A string ID and a tag are
/// known only when a map is built, so the words that hold them are
/// references.
pub fn install(root: &mut Block, refs: &mut Refs, scripts: &Scenario, names: &Names) {
    const ATOM_DATA: u32 = 0x10;
    /// The type of a call's own name.
    const HEAD: u16 = 2;
    let tags = names.tag_ids(refs);
    let [mut nodes, strings, definitions, globals, _] = scripts.table_bytes();
    let spare = SPARE_NODES.min(hs::MAX_NODES.saturating_sub(scripts.nodes().len()));
    nodes.2.resize(nodes.2.len() + spare * hs::Node::SIZE, 0);
    let mut block = Block::new(nodes.2);
    for (slot, node) in scripts.nodes().iter().enumerate() {
        if !node.live() || !node.atom() || node.global() || node.value_type() == HEAD {
            continue;
        }
        let data = (slot * hs::Node::SIZE) as u32 + ATOM_DATA;
        if node.opcode() == ty::STRING_ID {
            if let Some(text) = scripts.string(node.string_offset()).ok().filter(|t| !t.is_empty()) {
                block.string_id(data, text);
            }
        } else if ty::TAGS.contains(&node.opcode())
            && let Some(&(_, id)) = tags.get(&node.data())
        {
            block.tag_id(data, id);
        }
    }
    root.fixups.retain(|f| {
        !matches!(f.offset, at::NODES | at::STRINGS | at::SCRIPTS | at::GLOBALS | at::REFERENCES)
    });
    root.data(at::STRINGS, Block::new(strings.2));
    let count = |bytes: &[u8], size: usize| (bytes.len() / size) as u32;
    root.block(at::NODES, (scripts.nodes().len() + spare) as u32, block);
    root.block(at::SCRIPTS, count(&definitions.2, hs::Script::SIZE), Block::new(definitions.2));
    if !globals.2.is_empty() {
        root.block(at::GLOBALS, count(&globals.2, hs::Global::SIZE), Block::new(globals.2));
    }
    if !tags.is_empty() {
        let mut rows = Block::zeroed(8 * tags.len());
        for (i, (_, id)) in tags.values().enumerate() {
            rows.tag_ref(8 * i as u32, *id);
        }
        root.block(at::REFERENCES, tags.len() as u32, rows);
    }
}

