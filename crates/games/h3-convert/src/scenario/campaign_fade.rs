//! Build the direct-start display script. Linked encounters can wake the
//! transition from a mission thread instead of starting it independently.
//! See docs/games/h3/campaign.md, "Sierra 117 campaign opening".

use super::{Block, Result, invalid, name32};
use crate::campaign_scripts::{Lowered, Node, Op, lower};
use h3_map::campaign::scripts::OpeningScripts;

#[cfg(test)]
#[path = "campaign_fade_tests.rs"]
pub(super) mod tests;

const FADE: &str = "md_cc_fade_in";
const TITLE: &str = "cinematic_fade_to_title";

#[derive(Debug, PartialEq)]
pub(super) struct Transition {
    pub(super) before: Vec<i16>,
    between: [i16; 2],
    colour: [u32; 3],
    duration: i16,
    after: Vec<i16>,
}

impl Transition {
    /// A half-second fade from black, for a level with no authored handoff.
    pub(super) fn plain() -> Self {
        Self {
            before: Vec::new(),
            between: [1, 1],
            colour: [0; 3],
            duration: 15,
            after: vec![15],
        }
    }
}

fn duration(op: Op<'_>) -> Result<i16> {
    match op {
        Op::Short(ticks) if ticks >= 0 => Ok(ticks),
        _ => Err(invalid(
            "campaign fade requires a nonnegative literal duration",
        )),
    }
}

fn sleep(node: &Node<'_>) -> Result<i16> {
    match (node.op, node.args.as_slice()) {
        (Op::Sleep, [ticks]) => duration(ticks.op),
        _ => Err(invalid("invalid campaign fade sleep")),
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
    title_transition(delay, title)
}

pub(super) fn title_transition(delay: &Node<'_>, title: &Node<'_>) -> Result<Transition> {
    let mut transition = handoff(title)?;
    if transition.before.len() != 1 || transition.after.len() != 1 {
        return Err(invalid("unexpected campaign title timing"));
    }
    transition.before.insert(0, sleep(delay)?);
    Ok(transition)
}

pub(super) fn handoff(title: &Node<'_>) -> Result<Transition> {
    if title.op != Op::Begin {
        return Err(invalid("expected a campaign title body"));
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
    let (before, rest) = visual.split_at(visual.iter().take_while(|n| n.op == Op::Sleep).count());
    let [stop, camera, b, c, fade, after @ ..] = rest else {
        return Err(invalid("unexpected campaign title timing"));
    };
    if after.is_empty() {
        return Err(invalid("missing campaign fade wait"));
    }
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
        return Err(invalid("missing campaign camera handoff"));
    }
    let (Op::FadeIn, [r, g, b_colour, ticks]) = (fade.op, fade.args.as_slice()) else {
        return Err(invalid("invalid campaign title fade"));
    };
    let [Op::RealBits(red), Op::RealBits(green), Op::RealBits(blue)] = [r.op, g.op, b_colour.op]
    else {
        return Err(invalid("nonliteral campaign title colour"));
    };
    Ok(Transition {
        before: before.iter().map(|n| sleep(n)).collect::<Result<_>>()?,
        between: [sleep(b)?, sleep(c)?],
        colour: [red, green, blue],
        duration: duration(ticks.op)?,
        after: after.iter().map(|n| sleep(n)).collect::<Result<_>>()?,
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
    let (nodes, script, global) = visual(pitch, fade, FADE)?;
    install(root, nodes, script, global);
    Ok(())
}

pub(super) fn visual(pitch: i16, fade: &Transition, name: &str) -> Result<(Syntax, Block, Block)> {
    let (nodes, script, global, _) = visual_with_tail(pitch, fade, name)?;
    Ok((nodes, script, global))
}

// An insertion can continue its mission only after the final authored sleep.
pub(super) fn visual_with_tail(
    pitch: i16,
    fade: &Transition,
    name: &str,
) -> Result<(Syntax, Block, Block, usize)> {
    visual_with_wake(pitch, fade, name, None)
}

// Some openings wake the title before starting the camera transition.
pub(super) fn visual_with_wake(
    pitch: i16,
    fade: &Transition,
    name: &str,
    first: Option<(&str, u32)>,
) -> Result<(Syntax, Block, Block, usize)> {
    let mut nodes = Syntax::new();
    let init = nodes.push(7, 7, 9, NONE, pitch as u32);
    let mut global = Block::zeroed(0x28);
    name32(&mut global, 0, "g_player_start_pitch")?;
    global.put_u16(0x20, 7).put_u32(0x24, datum(init));

    let (begin, mut previous) = nodes.call(BEGIN);
    if let Some((title, slot)) = first {
        previous = wake(&mut nodes, previous, title, slot);
    }
    let previous = append_handoff(&mut nodes, previous, fade);
    let mut script = Block::zeroed(0x28);
    name32(&mut script, 0, name)?;
    script
        .put_u16(0x20, 0)
        .put_u16(0x22, 4)
        .put_u32(0x24, datum(begin));
    Ok((nodes, script, global, previous))
}

/// Reuse the same camera and fade sequence at a mid-mission handoff.
pub(super) fn append_handoff(nodes: &mut Syntax, mut previous: usize, fade: &Transition) -> usize {
    let mut append = |kind, args: &[(u16, u32)]| {
        let (call, mut arg) = nodes.call(kind);
        nodes.link(previous, call);
        previous = call;
        for &(ty, value) in args {
            let next = nodes.push(ty, ty, 9, NONE, value);
            nodes.link(arg, next);
            arg = next;
        }
    };
    for &delay in &fade.before {
        append(SLEEP, &[(7, delay as u32)]);
    }
    append(STOP, &[]);
    append(CAMERA, &[(5, 0)]);
    for delay in fade.between {
        append(SLEEP, &[(7, delay as u32)]);
    }
    let [r, g, b] = fade.colour;
    append(
        FADE_IN,
        &[(6, r), (6, g), (6, b), (7, fade.duration as u32)],
    );
    for &delay in &fade.after {
        append(SLEEP, &[(7, delay as u32)]);
    }
    previous
}

pub(super) fn install(root: &mut Block, nodes: Syntax, scripts: Block, globals: Block) {
    root.fixups
        .retain(|f| !matches!(f.offset, 0x1b0 | 0x1b8 | 0x1c0 | 0x238));
    root.data(0x1b0, Block::new(nodes.1))
        .block(0x1b8, (scripts.bytes.len() / 0x28) as u32, scripts)
        .block(0x1c0, (globals.bytes.len() / 0x28) as u32, globals)
        .block(0x238, (nodes.0.bytes.len() / STRIDE) as u32, nodes.0);
}

pub(super) fn wake(nodes: &mut Syntax, previous: usize, name: &str, script: u32) -> usize {
    let (call, head) = nodes.typed_call(22, "wake", 4);
    let token = nodes.token(name);
    let target = nodes.push(10, 10, 9, token, script);
    nodes.link(previous, call);
    nodes.link(head, target);
    call
}

// The direct start selects insertion zero. The H2 startup thread may run
// before its first player unit exists, so retry the positive count
// test each tick before evaluating any of the cooperative branches.
pub(super) fn player_gate(nodes: &mut Syntax, allegiances: &[[u16; 2]]) -> Result<(usize, usize)> {
    let (begin, first) = nodes.call(BEGIN);
    // The mission sets both directions before dispatching the insertion.
    // H2's team literal (type 45) stores the enum in the low word.
    let mut previous = first;
    for pair in allegiances {
        let (call, mut tail) = nodes.typed_call(309, "ai_allegiance", 4);
        nodes.link(previous, call);
        for &team in pair {
            let name = match team {
                1 => "player",
                2 => "human",
                3 => "covenant",
                5 => "sentinel",
                7 => "prophet",
                _ => {
                    return Err(invalid(format!(
                        "unsupported campaign alliance team {team}"
                    )));
                }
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
    Ok((begin, wait))
}

pub(super) fn schedule(
    lowered: &Lowered<'_>,
    bindings: &super::squads::Bindings<'_>,
    route: &h3_map::campaign::scripts::JungleRoute,
    names: &[&str],
) -> Result<(Syntax, Block, Block)> {
    let source = lowered.opening;
    let (mut nodes, mut scripts, mut globals) =
        visual(source.placement.script_pitch, &timing(lowered)?, FADE)?;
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
    let (startup, wait) = player_gate(&mut nodes, &source.allegiances)?;
    let previous = wake(&mut nodes, wait, "enc_chief_crater", 1);
    let entrance = super::checkpoint::volume_wait(
        &mut nodes,
        previous,
        names,
        "tv_enc_jungle_walk",
        &route.entrance,
    )?;
    let walking = wake(&mut nodes, entrance, "enc_jungle_walk", 3);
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
    if bindings.has_grunt_camp() {
        use super::checkpoint::camp::{SLOT, continue_camp};
        let group = bindings.groups.get(&17).and_then(|&i| u16::try_from(i).ok())
            .ok_or_else(|| invalid("missing Grunt Camp Covenant group"))?;
        let control = SLOT as usize * 0x28;
        globals.bytes.resize(control + 0x28, 0);
        let init = nodes.push(7, 7, 9, NONE, 0);
        name32(&mut globals, control, "g_gc_obj_control")?;
        globals.put_u16(control + 0x20, 7).put_u32(control + 0x24, datum(init));

        let arrive = super::checkpoint::volume_wait(
            &mut nodes, walking, names, "tv_enc_grunt_camp", &route.camp.entrance,
        )?;
        let entered = wake(&mut nodes, arrive, "enc_grunt_camp", 4);
        let (camp, head) = nodes.call(BEGIN);
        let (save, _) = nodes.typed_call(588, "game_save", 4);
        nodes.link(head, save);
        let reinforcements = "ai_gc_cov_reinforcements";
        let jackals = "ai_gc_jackal_spawn";
        let last = wake(&mut nodes, save, reinforcements, 5);
        let last = wake(&mut nodes, last, jackals, 6);
        let placed = super::squads::append_grunt_camp(&mut nodes, last, bindings)?;
        let (delay, args) = nodes.typed_call(19, "sleep", 4);
        let tick = nodes.push(7, 7, 9, NONE, 1);
        nodes.link(placed, delay);
        nodes.link(args, tick);
        continue_camp(&mut nodes, delay, names, &route.camp, group)?;

        let (reinforce, head) = nodes.call(BEGIN);
        super::squads::append_grunt_reinforcements(&mut nodes, head, bindings, SLOT)?;
        let (snipers, head) = nodes.call(BEGIN);
        super::squads::append_grunt_jackals(&mut nodes, head, bindings, &mut globals)?;
        scripts.bytes.resize(7 * 0x28, 0);
        for (slot, name, entry) in [
            (4, "enc_grunt_camp", camp), (5, reinforcements, reinforce), (6, jackals, snipers),
        ] {
            let at = slot * 0x28;
            name32(&mut scripts, at, name)?;
            scripts.put_u16(at + 0x20, 1).put_u16(at + 0x22, 4).put_u32(at + 0x24, datum(entry));
        }
        if bindings.has_path_a() {
            let at = globals.bytes.len();
            let slot = (at / 0x28) as u32;
            globals.bytes.resize(at + 0x28, 0);
            let init = nodes.push(7, 7, 9, NONE, 0);
            name32(&mut globals, at, "g_pa_obj_control")?;
            globals.put_u16(at + 0x20, 7).put_u32(at + 0x24, datum(init));
            let arrive = super::checkpoint::volume_wait(
                &mut nodes, entered, names, "tv_enc_path_a", &route.path_entrance,
            )?;
            let entered = wake(&mut nodes, arrive, "enc_path_a", 7);
            let (path, head) = nodes.call(BEGIN);
            let (save, _) = nodes.typed_call(588, "game_save", 4);
            nodes.link(head, save);
            let placed = super::squads::append_path_a(&mut nodes, save, bindings)?;
            let (delay, args) = nodes.typed_call(19, "sleep", 4);
            let tick = nodes.push(7, 7, 9, NONE, 1);
            nodes.link(placed, delay);
            nodes.link(args, tick);
            super::checkpoint::path_a(&mut nodes, delay, names, &route.path_a, slot, bindings)?;
            let at = scripts.bytes.len();
            scripts.bytes.resize(at + 0x28, 0);
            name32(&mut scripts, at, "enc_path_a")?;
            scripts.put_u16(at + 0x20, 1).put_u16(at + 0x22, 4).put_u32(at + 0x24, datum(path));
            if bindings.has_substation() {
                super::squads::schedule_substation(
                    &mut nodes, entered, &mut scripts, &mut globals, bindings, route, names,
                )?;
            }
        }
    }
    Ok((nodes, scripts, globals))
}
