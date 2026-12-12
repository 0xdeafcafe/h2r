//! The visual transition for a direct start in the active crater zone.
//! The full encounter owns this wake when mission scheduling is present.
//! See docs/games/h3/scenario.md, "Sierra 117 campaign opening".

use super::{Block, Result, invalid, name32};
use crate::campaign_scripts::{Node, Op, lower};
use h3_map::campaign::scripts::OpeningScripts;

#[cfg(test)]
#[path = "campaign_fade_tests.rs"]
mod tests;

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
    let lowered = lower(source, &[]);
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
    let timing = transition(&lowered.scripts[&wake], &lowered.scripts[&title], title)?;
    emit(root, pitch, &timing)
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

fn datum(slot: usize) -> u32 {
    ((0x8000 | slot as u32) << 16) | slot as u32
}

// The bounded opening program contains a single global initializer and
// a begin with eight calls. No H3 datum, string offset or opcode survives.
struct Syntax(Block);

impl Syntax {
    fn push(&mut self, opcode: u16, ty: u16, flags: u16, token: u32, value: u32) -> usize {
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

    fn link(&mut self, slot: usize, next: usize) {
        self.0.put_u32(slot * STRIDE + 8, datum(next));
    }

    // Return the call slot and the last child, initially its name atom.
    fn call(&mut self, (opcode, token): (u16, u32)) -> (usize, usize) {
        let head = self.0.bytes.len() / STRIDE + 1;
        let call = self.push(opcode, 4, 8, NONE, datum(head));
        let name = self.push(opcode, 2, 9, token, 0);
        (call, name)
    }
}

fn emit(root: &mut Block, pitch: i16, fade: &Transition) -> Result<()> {
    let mut nodes = Syntax(Block::zeroed(0));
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
    root.data(0x1b0, Block::new(NAMES.to_vec()))
        .block(0x1b8, 1, script)
        .block(0x1c0, 1, global)
        .block(0x238, (nodes.0.bytes.len() / STRIDE) as u32, nodes.0);
    Ok(())
}
