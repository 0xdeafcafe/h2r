//! One logical beach insertion across two collision slots. Selecting an
//! adjacent collision tree must never restart the intro or imply a live AI.
use super::opening_threads::{append_scripts, delay, save, table, word};
use super::{Block, H3Map, Mission, Opening, Result, checkpoint, fade, invalid, name32};
use crate::campaign_scripts::lower_body;
use crate::scenario::placement;
use fade::Syntax;
use h3_map::campaign::scripts::{Program, covenant::*};
use map::scenario_layout::{BlockKind, OBJECT_NAME_STRIDE, OBJECT_NAMES, block};
use std::io::{Read, Seek};

mod tower;
pub use tower::schedule_tower;
#[cfg(test)]
pub(crate) use tower::check_tower;

// The name table keeps holes when an export fails. A script must still
// resolve each referenced name to its own placement and creation policy.
fn check_placement(
    root: &Block,
    index: usize,
    name: &str,
    kind: BlockKind,
    scripted: bool,
) -> Result<()> {
    let stride = OBJECT_NAME_STRIDE as usize;
    let row = table(root, OBJECT_NAMES, stride)?
        .chunks_exact(stride)
        .nth(index)
        .ok_or_else(|| invalid(format!("missing Covenant object {name}")))?;
    if name.len() >= 32 || !row.starts_with(name.as_bytes()) || row[name.len()] != 0 {
        return Err(invalid(format!("wrong Covenant object name at {index}")));
    }
    let (ty, slot) = (word(row, 0x20), word(row, 0x22));
    let layout = block(kind);
    if slot == u16::MAX || layout.object_type.map(|v| v as u16) != Some(ty) {
        return Err(invalid(format!("unbound Covenant object {name} at {index}")));
    }
    let stride = layout.stride as usize;
    let placement = table(root, layout.offset, stride)?
        .chunks_exact(stride)
        .nth(usize::from(slot))
        .ok_or_else(|| invalid(format!("missing Covenant placement {name}")))?;
    // Never-placed objects cannot be created by either route.
    if usize::from(word(placement, placement::NAME)) != index
        || word(placement, placement::FLAGS) & 0x41 != u16::from(scripted)
    {
        return Err(invalid(format!("invalid scripted Covenant placement {name}")));
    }
    Ok(())
}

fn create(
    n: &mut Syntax,
    tail: usize,
    root: &Block,
    index: usize,
    name: &str,
    kind: BlockKind,
) -> Result<usize> {
    check_placement(root, index, name, kind, true)?;
    let (call, arg) = n.typed_call(46, "object_create", 4);
    let token = n.token(name);
    let target = n.push(56, 56, 9, token, index as u32);
    n.link(tail, call);
    n.link(arg, target);
    Ok(call)
}

fn random_delay(n: &mut Syntax, tail: usize, [lo, hi]: [i16; 2]) -> usize {
    let (sleep, head) = n.typed_call(19, "sleep", 4);
    let (range, args) = n.typed_call(124, "random_range", 7);
    let low = n.push(7, 7, 9, u32::MAX, lo as u32);
    let high = n.push(7, 7, 9, u32::MAX, hi as u32);
    n.link(tail, sleep);
    n.link(head, range);
    n.link(args, low);
    n.link(low, high);
    sleep
}

fn unary(n: &mut Syntax, tail: usize, op: u16, name: &str, ty: u16, value: u32) -> usize {
    let (call, head) = n.typed_call(op, name, 4);
    let arg = n.push(ty, ty, 9, u32::MAX, value);
    n.link(tail, call);
    n.link(head, arg);
    call
}

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    link(root, map, mission, opening, &program, None)
}

fn link<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    program: &Program,
    tower: Option<&tower::Link<'_>>,
) -> Result<()> {
    let plan = beach(map, mission, opening, program)?;
    let [setup, offer, intro, main] = THREADS;
    let timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    let (mut n, mut scripts, mut globals, display) =
        fade::visual_with_tail(opening.script_pitch, &timing, setup)?;
    scripts.put_u16(0x20, 1);
    globals.bytes.resize(2 * 0x28, 0);
    name32(&mut globals, 0x28, INDEX)?;
    let zero = n.push(7, 7, 9, u32::MAX, 0);
    globals
        .put_u16(0x28 + 0x20, 7)
        .put_u32(0x28 + 0x24, fade::datum(zero));

    let (startup, players) = fade::player_gate(&mut n, &plan.alliances)?;
    let assigned = checkpoint::objective(&mut n, players, INDEX, 1, 1, false);
    let (ready, head) = n.typed_call(21, "sleep_until", 4);
    let (test, args) = n.typed_call(17, ">=", 5);
    let token = n.token(INDEX);
    let index = n.push(7, 7, 13, token, 1);
    let one = n.push(7, 7, 9, u32::MAX, 1);
    n.link(assigned, ready);
    n.link(head, test);
    n.link(args, index);
    n.link(index, one);
    fade::wake(&mut n, ready, intro, 2);

    let (start, head) = n.typed_call(0, "begin", 4);
    let visible = delay(&mut n, head, plan.intro_delay);
    let objective = fade::wake(&mut n, visible, offer, 1);
    let mut tail = fade::wake(&mut n, objective, setup, 0);
    for (i, kind) in [BlockKind::Scenery, BlockKind::Vehicles, BlockKind::Vehicles]
        .into_iter()
        .enumerate()
    {
        tail = create(&mut n, tail, root, plan.objects[i], OBJECTS[i], kind)?;
    }
    let (show, head) = n.typed_call(0, "begin", 4);
    unary(&mut n, head, 751, "objectives_show_up_to", 8, plan.objective);

    // The source flags are already the four H2 player starts. The on-foot
    // path has no passenger seats to load or unload. Both direct requests
    // are unconditional and their intervening delays belong to this thread.
    let enabled = unary(&mut n, display, 474, "player_enable_input", 5, 1);
    let mobile = unary(&mut n, enabled, 475, "player_disable_movement", 5, 0);
    let saved = save(&mut n, mobile);
    let mut tail = delay(&mut n, saved, plan.exit_delay);
    for &range in &plan.unload {
        tail = random_delay(&mut n, tail, range)
    }
    let done = delay(&mut n, tail, plan.save_delay);
    let (immediate, _) = n.typed_call(591, "game_save_immediate", 4);
    n.link(done, immediate);
    append_scripts(
        &mut scripts,
        vec![(offer, 1, show), (intro, 1, start), (main, 0, startup)],
    )?;
    if let Some(tower) = tower {
        tower.append(&mut n, &mut scripts, &mut globals)?;
    }
    fade::install(root, n, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, opening: &Opening) {
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = beach(map, mission, opening, &program).unwrap();
    assert_eq!(plan.objects, [99, 121, 122]);
    assert_eq!((plan.intro_delay, plan.exit_delay, plan.save_delay), (1, 20, 30));
    assert_eq!(plan.unload, [[5, 15]; 4]);
    // These are independent predicates. A collision-slot change cannot
    // satisfy a squad check, nor can an unoccupied vehicle placement.
    let script = |name: &str| &program.scripts.iter().find(|s| s.name == name).unwrap().root.args;
    let name = |e: &h3_map::campaign::scripts::Expr, s: &str| e.name.as_deref() == Some(s);
    let guards = script("beach_start");
    let live = &guards[0].args[0];
    assert!(name(live, ">=") && name(&live.args[0], "ai_living_count"));
    assert!(name(&live.args[0].args[0], "beach_pelican"));
    assert!(name(&guards[1].args[0], "beach_saves01"));
    let hud = &script("objective_1_set_hud")[0].args[0];
    assert!(name(hud, "or") && name(&hud.args[0].args[0], "vol_patha_choppers"));
    assert!(name(&hud.args[1], "and") && name(&hud.args[1].args[1], "any_players_in_vehicle"));
    assert!(name(&hud.args[1].args[0].args[0].args[0], "patha_pelican"));
    let mounted = &script("path_a_game_save01")[0].args[0];
    assert!(name(mounted, "and") && name(&mounted.args[0].args[0], "vol_beach_banshee_fight"));
    assert!(name(&mounted.args[1], "any_players_in_vehicle"));

    let setup = program.scripts.iter_mut().find(|s| s.name == THREADS[0]).unwrap();
    setup
        .root
        .args
        .retain(|e| e.name.as_deref() != Some("game_save_immediate"));
    assert!(beach(map, mission, opening, &program).is_err());
    verify(root, opening);
}

#[cfg(test)]
pub(crate) fn check_covenant_slots(root: &Block, opening: &Opening, source_volumes: usize) {
    use super::{BSP, BSPS, start};
    assert_eq!(table(root, BSPS, BSP).unwrap().len(), 2 * BSP);
    assert_eq!(opening.members.len(), 3);
    let layout = block(BlockKind::StartingLocations);
    let starts = table(root, layout.offset, layout.stride as usize).unwrap();
    assert_eq!(starts.len(), 4 * layout.stride as usize);
    for (row, source) in starts.chunks_exact(layout.stride as usize).zip(&opening.starts) {
        assert_eq!(word(row, start::BSP), 0);
        for (bytes, coord) in row[..12].chunks_exact(4).zip(source.position) {
            assert_eq!(bytes, coord.to_le_bytes());
        }
    }
    let rows = table(root, 0x130, 14).unwrap();
    let mut edges = Vec::new();
    for row in rows.chunks_exact(14) {
        assert!(usize::from(word(row, 0)) >= source_volumes);
        edges.push((word(row, 2), word(row, 4)));
    }
    edges.sort_unstable();
    assert_eq!(edges, [(0, 1), (1, 0)]);
    verify(root, opening);
}

#[cfg(test)]
fn verify(root: &Block, opening: &Opening) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), 4);
    assert_eq!(scenario.script(THREADS[3]).unwrap().kind(), 0);
    for omitted in [
        "beach_start",
        "beach_saves01",
        "patha_start",
        "path_a_game_save01",
        "objective_1_set_hud",
    ] {
        assert!(scenario.script(omitted).is_err());
    }
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 2048;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings.bind(
        38,
        Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 1 } else { 0 }))),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    let mut checkpoint = None;
    for tick in 0..=350 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick == 9 {
            assert_eq!(vm.global(1).unwrap().short(), 0)
        }
        if checkpoint.is_none() && host.counts.contains_key(&588) {
            checkpoint = Some((tick, vm.export_state().encode(), host.seed));
        }
    }
    assert_eq!(vm.global(0).unwrap().short(), opening.script_pitch);
    assert_eq!(vm.global(1).unwrap().short(), 1);
    for op in [751, 555, 449, 552, 474, 475, 588, 591] {
        assert_eq!(host.counts.get(&op), Some(&1), "{op}")
    }
    let created = host
        .log
        .iter()
        .filter(|c| c.index == 46)
        .map(|c| c.arguments[0] as u16)
        .collect::<Vec<_>>();
    assert_eq!(created, [99, 121, 122]);
    // Slot 1 is another collision owner in set_beach_cin. It cannot stand
    // in for either a transport arrival or a change of H3 zone.
    assert!(!host.counts.contains_key(&510));
    let call = |op| host.log.iter().find(|c| c.index == op).unwrap();
    assert_eq!(call(751).arguments, [0]);
    assert_eq!(call(449).arguments, [0]);
    assert_eq!(call(552).arguments, [0, 0, 0, 15]);
    assert_eq!(call(474).arguments, [1]);
    assert_eq!(call(475).arguments, [0]);
    assert!(call(751).tick < call(552).tick);
    assert_eq!(call(552).tick, call(555).tick + 2);
    assert_eq!(call(588).tick, call(552).tick + 25);
    let (saved, state, seed) = checkpoint.unwrap();
    let forced = call(591).tick;
    assert!((70..=106).contains(&(forced - saved)));
    // Engine RNG is external to VmState. Rewind both parts of the first
    // checkpoint, preserving the precise draw sequence before the second.
    let mut again = RecordingEngine::new(Policy::Neutral);
    again.keep = 128;
    again.seed = seed;
    let mut resumed = Vm::new(&scenario, &catalog, &image);
    resumed.import_state(VmState::decode(&state).unwrap()).unwrap();
    for tick in saved + 1..=350 {
        again.time = tick;
        assert_eq!(resumed.update(&mut again), Pass::Done);
        assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
    }
    assert_eq!(again.seed, host.seed);
    assert_eq!(
        again.log.iter().map(|c| (c.tick, c.index)).collect::<Vec<_>>(),
        [(forced, 591)]
    );
}
