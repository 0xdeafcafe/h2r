//! Build the direct-start script tables. Without linked allies the display
//! transition runs alone. With allies the crater encounter wakes it.
//! See docs/games/h3/scenario.md, "Sierra 117 campaign opening".

use super::{Block, Result, invalid, name32};
use crate::campaign_scripts::{Lowered, Node, Op, lower};
use h3_map::campaign::scripts::OpeningScripts;

#[cfg(test)]
#[path = "campaign_fade_tests.rs"]
pub(super) mod tests;

const FADE: &str = "md_cc_fade_in";
const TITLE: &str = "cinematic_fade_to_title";

#[derive(Debug, PartialEq)]
struct Transition {
    before: [i16; 4],
    colour: [u32; 3],
    duration: i16,
    after: i16,
}

fn duration(op: Op<'_>) -> Result<i16> {
    match op {
        Op::Short(ticks) if ticks >= 0 => Ok(ticks),
        _ => Err(invalid(
            "Sierra fade requires a nonnegative literal duration",
        )),
    }
}

fn sleep(node: &Node<'_>) -> Result<i16> {
    match (node.op, node.args.as_slice()) {
        (Op::Sleep, [ticks]) => duration(ticks.op),
        _ => Err(invalid("invalid Sierra fade sleep")),
    }
}

fn transition(wake: &Node<'_>, title: &Node<'_>, target: usize) -> Result<Transition> {
    // The reader verifies that enc_chief_crater wakes this dormant
    // script. Take direct statements only, keeping each authored wait.
    let [delay, diagnostic, invoke] = wake.args.as_slice() else {
        return Err(invalid("unexpected Sierra fade wake"));
    };
    if wake.op != Op::Begin
        || diagnostic.op != Op::If
        || invoke.op != Op::Call(target)
        || title.op != Op::Begin
    {
        return Err(invalid("invalid Sierra fade call chain"));
    }
    // This export starts in gameplay. The title's temporary bars,
    // player and AI state changes have no matching entry here. Do not
    // switch those systems or run the encounter's other wakes.
    let visual: Vec<_> = title
        .args
        .iter()
        .filter(|n| {
            matches!(
                n.source.name.as_deref(),
                Some("sleep" | "fade_in" | "fade_out" | "cinematic_stop" | "camera_control")
            )
        })
        .collect();
    let [a, stop, camera, b, c, fade, after] = visual.as_slice() else {
        return Err(invalid("unexpected Sierra title timing"));
    };
    if stop.op != Op::CinematicStop
        || camera.op != Op::CameraControl
        || !matches!(
            camera.args.as_slice(),
            [Node {
                op: Op::Boolean(false),
                ..
            }]
        )
    {
        return Err(invalid("missing Sierra camera handoff"));
    }
    let (Op::FadeIn, [r, g, b_colour, ticks]) = (fade.op, fade.args.as_slice()) else {
        return Err(invalid("invalid Sierra title fade"));
    };
    let [Op::RealBits(red), Op::RealBits(green), Op::RealBits(blue)] = [r.op, g.op, b_colour.op]
    else {
        return Err(invalid("nonliteral Sierra title colour"));
    };
    Ok(Transition {
        before: [sleep(delay)?, sleep(a)?, sleep(b)?, sleep(c)?],
        colour: [red, green, blue],
        duration: duration(ticks.op)?,
        after: sleep(after)?,
    })
}

pub(super) fn write(root: &mut Block, pitch: i16, source: &OpeningScripts) -> Result<()> {
    let timing = timing(&lower(source, &[]))?;
    emit(root, pitch, &timing)
}

fn timing(lowered: &Lowered<'_>) -> Result<Transition> {
    let source = lowered.opening;
    let script = |name: &str| {
        source
            .program
            .scripts
            .iter()
            .position(|s| s.name == name)
            .filter(|i| lowered.scripts.contains_key(i))
            .ok_or_else(|| invalid(format!("missing Sierra fade dependency {name}")))
    };
    let wake = script(FADE)?;
    let title = script(TITLE)?;
    transition(&lowered.scripts[&wake], &lowered.scripts[&title], title)
}

// The H2 Xbox executable's five descriptors, verified by the disc test.
// String offsets refer to this scenario's new data reference.
const NAMES: &[u8] = b"begin\0sleep\0fade_in\0cinematic_stop\0camera_control\0";
const BEGIN: (u16, u32) = (0, 0);
const SLEEP: (u16, u32) = (19, 6);
const FADE_IN: (u16, u32) = (552, 12);
const STOP: (u16, u32) = (555, 20);
const CAMERA: (u16, u32) = (449, 35);
const NONE: u32 = u32::MAX;
const STRIDE: usize = 20;

pub(super) fn datum(slot: usize) -> u32 {
    ((0x8000 | slot as u32) << 16) | slot as u32
}

// Fresh H2 nodes and their scenario-local token table. No H3 datum,
// string offset or opcode survives the link.
pub(super) struct Syntax(pub(super) Block, pub(super) Vec<u8>);

impl Syntax {
    pub(super) fn new() -> Self {
        Self(Block::zeroed(0), NAMES.to_vec())
    }

    pub(super) fn token(&mut self, name: &str) -> u32 {
        let offset = self.1.len() as u32;
        self.1.extend_from_slice(name.as_bytes());
        self.1.push(0);
        offset
    }

    pub(super) fn push(
        &mut self,
        opcode: u16,
        ty: u16,
        flags: u16,
        token: u32,
        value: u32,
    ) -> usize {
        let at = self.0.bytes.len();
        let slot = at / STRIDE;
        self.0.bytes.resize(at + STRIDE, 0);
        self.0
            .put_u16(at, (datum(slot) >> 16) as u16)
            .put_u16(at + 2, opcode)
            .put_u16(at + 4, ty)
            .put_u16(at + 6, flags)
            .put_u32(at + 8, NONE)
            .put_u32(at + 12, token)
            .put_u32(at + 16, value);
        slot
    }

    pub(super) fn link(&mut self, slot: usize, next: usize) {
        self.0.put_u32(slot * STRIDE + 8, datum(next));
    }

    // Return the call slot and the last child, initially its name atom.
    pub(super) fn call(&mut self, (opcode, token): (u16, u32)) -> (usize, usize) {
        self.call_with_type(opcode, token, 4)
    }

    pub(super) fn typed_call(&mut self, opcode: u16, name: &str, ty: u16) -> (usize, usize) {
        let token = self.token(name);
        self.call_with_type(opcode, token, ty)
    }

    fn call_with_type(&mut self, opcode: u16, token: u32, ty: u16) -> (usize, usize) {
        let head = self.0.bytes.len() / STRIDE + 1;
        let call = self.push(opcode, ty, 8, NONE, datum(head));
        let name = self.push(opcode, 2, 9, token, 0);
        (call, name)
    }
}

fn emit(root: &mut Block, pitch: i16, fade: &Transition) -> Result<()> {
    let (nodes, script, global) = visual(pitch, fade)?;
    install(root, nodes, script, global);
    Ok(())
}

fn visual(pitch: i16, fade: &Transition) -> Result<(Syntax, Block, Block)> {
    let mut nodes = Syntax::new();
    let init = nodes.push(7, 7, 9, NONE, pitch as u32);
    let mut global = Block::zeroed(0x28);
    name32(&mut global, 0, "g_player_start_pitch")?;
    global.put_u16(0x20, 7).put_u32(0x24, datum(init));

    let (begin, mut previous) = nodes.call(BEGIN);
    let [first, second, third, fourth] = fade.before;
    let [r, g, b] = fade.colour;
    let calls: [((u16, u32), &[(u16, u32)]); 8] = [
        (SLEEP, &[(7, first as u32)]),
        (SLEEP, &[(7, second as u32)]),
        (STOP, &[]),
        (CAMERA, &[(5, 0)]),
        (SLEEP, &[(7, third as u32)]),
        (SLEEP, &[(7, fourth as u32)]),
        (
            FADE_IN,
            &[(6, r), (6, g), (6, b), (7, fade.duration as u32)],
        ),
        (SLEEP, &[(7, fade.after as u32)]),
    ];
    for (kind, args) in calls {
        let (call, mut arg) = nodes.call(kind);
        nodes.link(previous, call);
        previous = call;
        for &(ty, value) in args {
            let next = nodes.push(ty, ty, 9, NONE, value);
            nodes.link(arg, next);
            arg = next;
        }
    }
    let mut script = Block::zeroed(0x28);
    name32(&mut script, 0, FADE)?;
    script
        .put_u16(0x20, 0)
        .put_u16(0x22, 4)
        .put_u32(0x24, datum(begin));
    Ok((nodes, script, global))
}

pub(super) fn install(root: &mut Block, nodes: Syntax, scripts: Block, globals: Block) {
    root.fixups
        .retain(|f| !matches!(f.offset, 0x1b0 | 0x1b8 | 0x1c0 | 0x238));
    root.data(0x1b0, Block::new(nodes.1))
        .block(0x1b8, (scripts.bytes.len() / 0x28) as u32, scripts)
        .block(0x1c0, (globals.bytes.len() / 0x28) as u32, globals)
        .block(0x238, (nodes.0.bytes.len() / STRIDE) as u32, nodes.0);
}

fn wake(nodes: &mut Syntax, previous: usize, name: &str, script: u32) -> usize {
    let (call, head) = nodes.typed_call(22, "wake", 4);
    let token = nodes.token(name);
    let target = nodes.push(10, 10, 9, token, script);
    nodes.link(previous, call);
    nodes.link(head, target);
    call
}

// The direct start selects insertion zero. The H2 startup thread may run
// before its first player unit exists, so retry Sierra's positive count
// test each tick before evaluating any of the cooperative branches.
fn player_gate(nodes: &mut Syntax, source: &OpeningScripts) -> Result<(usize, usize)> {
    let (begin, first) = nodes.call(BEGIN);
    // mission_jungle sets both directions before dispatching the insertion.
    // H2's team literal (type 45) stores the enum in the low word.
    let mut previous = first;
    for pair in &source.allegiances {
        let (call, mut tail) = nodes.typed_call(309, "ai_allegiance", 4);
        nodes.link(previous, call);
        for &team in pair {
            let name = match team {
                1 => "player",
                2 => "human",
                3 => "covenant",
                _ => return Err(invalid(format!("unsupported Sierra alliance team {team}"))),
            };
            let token = nodes.token(name);
            let arg = nodes.push(45, 45, 9, token, 0xffff_0000 | u32::from(team));
            nodes.link(tail, arg);
            tail = arg;
        }
        previous = call;
    }
    let (wait, test) = nodes.typed_call(21, "sleep_until", 4);
    let (positive, args) = nodes.typed_call(15, ">", 5);
    let (count, list) = nodes.typed_call(38, "list_count", 7);
    let (players, _) = nodes.typed_call(28, "players", 31);
    let zero = nodes.push(7, 7, 9, NONE, 0);
    let period = nodes.push(7, 7, 9, NONE, 1);
    nodes.link(previous, wait);
    nodes.link(test, positive);
    nodes.link(positive, period);
    nodes.link(args, count);
    nodes.link(list, players);
    nodes.link(count, zero);
    Ok((begin, wake(nodes, wait, "enc_chief_crater", 1)))
}

pub(super) fn schedule(
    lowered: &Lowered<'_>,
    bindings: &super::squads::Bindings<'_>,
    route: &h3_map::campaign::scripts::JungleRoute,
    names: &[&str],
) -> Result<(Syntax, Block, Block)> {
    let source = lowered.opening;
    let (mut nodes, mut scripts, mut globals) =
        visual(source.placement.script_pitch, &timing(lowered)?)?;
    globals.bytes.resize(4 * 0x28, 0);
    for (slot, name, ty) in [
        (1, "debug", 5),
        (2, "g_cc_obj_control", 7),
        (3, "g_jw_obj_control", 7),
    ] {
        let at = slot * 0x28;
        let init = nodes.push(ty, ty, 9, NONE, 0);
        name32(&mut globals, at, name)?;
        globals
            .put_u16(at + 0x20, ty)
            .put_u32(at + 0x24, datum(init));
    }

    // Keep the fade on its own thread while the encounter polls tv_cc_01.
    let (encounter, head) = nodes.call(BEGIN);
    let previous = super::squads::append_placements(&mut nodes, head, bindings)?;
    let previous = wake(&mut nodes, previous, FADE, 0);
    let resume = super::checkpoint::append(&mut nodes, previous, lowered)?;
    super::checkpoint::objectives(
        &mut nodes,
        resume,
        &route.crater,
        "g_cc_obj_control",
        2,
        names,
        Some(&source.resume),
    )?;

    // The verified direct insertion fixes g_insertion_index at one. The
    // alternative insertion bypass (>= 2) is false and the wake (<= 2)
    // is enabled. The mission does not wait for the crater thread to end.
    let (startup, previous) = player_gate(&mut nodes, source)?;
    let entrance = super::checkpoint::volume_wait(
        &mut nodes,
        previous,
        names,
        "tv_enc_jungle_walk",
        &route.entrance,
    )?;
    wake(&mut nodes, entrance, "enc_jungle_walk", 3);
    let (jungle, head) = nodes.call(BEGIN);
    let (save, _) = nodes.typed_call(588, "game_save", 4);
    nodes.link(head, save);
    let last = super::checkpoint::objectives(
        &mut nodes,
        save,
        &route.jungle,
        "g_jw_obj_control",
        3,
        names,
        None,
    )?;
    if bindings.has_jungle_walk() {
        let placed = super::squads::append_jungle_walk(&mut nodes, last, bindings)?;
        super::checkpoint::after_placements(&mut nodes, placed, names, &route.after_placements)?;
    }

    scripts.bytes.resize(4 * 0x28, 0);
    scripts.put_u16(0x20, 1);
    for (slot, name, kind, entry) in [
        (1, "enc_chief_crater", 1, encounter),
        (2, "mission_jungle", 0, startup),
        (3, "enc_jungle_walk", 1, jungle),
    ] {
        let at = slot * 0x28;
        name32(&mut scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, kind)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, datum(entry));
    }
    Ok((nodes, scripts, globals))
}
