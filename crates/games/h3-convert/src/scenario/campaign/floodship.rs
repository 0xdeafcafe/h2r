//! The mission thread wakes the ship encounter, which in turn arms the
//! control waiter before requesting its save. All three run independently.
use super::*;
use crate::scenario::campaign::opening_threads::{append_scripts, delay, require_object, word, zero_shorts};
use crate::scenario::{
    CONTROL_PALETTE, CONTROL_PALETTE_STRIDE, CONTROL_PLACEMENT, CONTROLS, DEVICE_GROUP, DEVICE_GROUPS,
    object_type, placement,
};
use h3_map::campaign::transition::Floodship;
use map::scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES};

const ENCOUNTER: &str = "enc_floodship";
const VOLUME: &str = "tv_enc_floodship";
const ENDING: &str = "050_floodvoi_mission_won";
const CONTROL: &str = "g_fs_obj_control";
const GROUP: &str = "dg_cortana";

// Look up the compact H2 control row by its preserved object name. Neither
// the row nor its palette index is necessarily the H3 placement ordinal.
fn bind(root: &Block, source: &Floodship) -> Result<()> {
    let bad = || invalid("unbound Floodship Cortana control");
    let index = source.group as u16;
    let group = block(root, DEVICE_GROUPS, DEVICE_GROUP)?
        .bytes
        .chunks_exact(DEVICE_GROUP)
        .nth(usize::from(index))
        .ok_or_else(bad)?;
    if !group.starts_with(b"dg_cortana\0")
        || group[0x20..0x24] != [0; 4]
        || group[0x24..0x28] != 1u32.to_le_bytes()
    {
        return Err(bad());
    }
    require_object(root, source.control, "sw_cortana", object_type::CONTROL)?;
    let stride = OBJECT_NAME_STRIDE as usize;
    let names = block(root, OBJECT_NAMES, stride)?;
    let at = word(&names.bytes, source.control * stride + 0x22);
    let row = block(root, CONTROLS, CONTROL_PLACEMENT)?
        .bytes
        .chunks_exact(CONTROL_PLACEMENT)
        .nth(usize::from(at))
        .ok_or_else(bad)?;
    let flags = |start: usize| u32::from_le_bytes(row[start..start + 4].try_into().unwrap());
    let palette = block(root, CONTROL_PALETTE, CONTROL_PALETTE_STRIDE)?;
    let offset = usize::from(word(row, placement::PALETTE)) * CONTROL_PALETTE_STRIDE;
    if usize::from(word(row, placement::NAME)) != source.control
        || flags(placement::FLAGS) != 0
        || word(row, placement::POWER_GROUP) != u16::MAX
        || word(row, placement::POSITION_GROUP) != index
        || flags(placement::DEVICE_FLAGS) != 4
        || flags(placement::OWN_FLAGS) != 1
        || offset >= palette.bytes.len()
        || !matches!(field(palette, offset as u32)?, FixupKind::TagRef(_))
    {
        return Err(bad());
    }
    Ok(())
}

fn call(n: &mut fade::Syntax, tail: usize, op: u16, name: &str, args: &[(u16, u32)]) -> usize {
    let (call, mut head) = n.typed_call(op, name, 4);
    n.link(tail, call);
    for &(ty, value) in args {
        let next = n.push(ty, ty, 9, u32::MAX, value);
        n.link(head, next);
        head = next;
    }
    call
}

fn fade_out(n: &mut fade::Syntax, tail: usize, ticks: i16) -> usize {
    call(
        n,
        tail,
        553,
        "fade_out",
        &[(6, 0), (6, 0), (6, 0), (7, ticks as u32)],
    )
}

fn ending(n: &mut fade::Syntax, source: &Floodship) -> usize {
    let (begin, head) = n.typed_call(0, "begin", 4);
    let (wait, args) = n.typed_call(21, "sleep_until", 4);
    let (positive, lhs) = n.typed_call(15, ">", 5);
    let (read, operand) = n.typed_call(259, "device_group_get", 6);
    let token = n.token(GROUP);
    let group = n.push(18, 18, 9, token, source.group);
    let zero = n.push(6, 6, 9, u32::MAX, 0);
    n.link(head, wait);
    n.link(args, positive);
    n.link(lhs, read);
    n.link(operand, group);
    n.link(read, zero);

    let mut tail = call(n, wait, 752, "objectives_finish_up_to", &[(8, source.objective)]);
    for ticks in source.before_fade {
        tail = delay(n, tail, ticks);
    }
    tail = fade_out(n, tail, source.fade_ticks);
    let [hold, settle, pause, resume] = source.after_fade;
    tail = delay(n, tail, hold);
    tail = call(n, tail, 554, "cinematic_start", &[]);
    tail = call(n, tail, 449, "camera_control", &[(5, 1)]);
    tail = call(n, tail, 474, "player_enable_input", &[(5, 0)]);
    tail = call(n, tail, 475, "player_disable_movement", &[(5, 0)]);
    tail = delay(n, tail, settle);
    tail = call(n, tail, 298, "ai_erase_all", &[]);
    tail = delay(n, tail, pause);
    // No H3 film is installed. Take the non-playtest end_mission path
    // after the source cleanup delay, without synthesizing a film duration.
    tail = delay(n, tail, resume);
    tail = fade_out(n, tail, 0);
    tail = call(n, tail, 555, "cinematic_stop", &[]);
    tail = call(n, tail, 449, "camera_control", &[(5, 0)]);
    call(n, tail, 566, "game_won", &[]);
    begin
}

pub(super) fn append(
    root: &Block,
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    globals: &mut Block,
    names: &[&str],
    previous: usize,
    source: &Floodship,
) -> Result<()> {
    bind(root, source)?;
    let slot = (globals.bytes.len() / 0x28) as u32;
    let first = (scripts.bytes.len() / 0x28) as u32;
    zero_shorts(nodes, globals, &[CONTROL])?;
    let gate = checkpoint::volume_wait(nodes, previous, names, VOLUME, &source.dispatch)?;
    fade::wake(nodes, gate, ENCOUNTER, first);
    let (encounter, head) = nodes.typed_call(0, "begin", 4);
    let armed = fade::wake(nodes, head, ENDING, first + 1);
    let assigned = checkpoint::objective(nodes, armed, CONTROL, slot, 1, false);
    checkpoint::objective(nodes, assigned, CONTROL, slot, 1, true);
    let end = ending(nodes, source);
    append_scripts(scripts, vec![(ENCOUNTER, 1, encounter), (ENDING, 1, end)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::campaign::{Sections, objects};
    use crate::scenario::{Level, ROOT, Report};
    use h1_store::Refs;
    use h3_map::campaign;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    #[test]
    #[ignore = "reads Floodgate and exercises its final checkpoint on the Xbox Halo 2 script VM"]
    fn disc_floodship_requires_cortana_after_restore() {
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let entry = campaign::inventory(image().unwrap())
            .unwrap()
            .into_iter()
            .find(|e| e.info.map_id == 3050)
            .unwrap();
        let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
        let map = &mut set.main;
        let mission = campaign::read_mission(map, &entry).unwrap();
        let s = &mission.scenario.root;
        let mut program = Program::read(s).unwrap();
        let plan = workertown_to_warehouse(map, &mission, &program)
            .unwrap()
            .floodship;
        assert_eq!((plan.dispatch.volume, plan.dispatch.interval), (90, 1));
        assert_eq!((plan.group, plan.control), (0xe564_0000, 77));
        assert_eq!(
            (plan.before_fade, plan.fade_ticks, plan.after_fade),
            ([1, 10, 5], 30, [30, 1, 1, 5])
        );
        // Accepting zero here would complete the mission on the first poll.
        let script = program.scripts.iter_mut().find(|s| s.name == ENDING).unwrap();
        script.root.args[0].args[0].name = Some(">=".into());
        assert!(workertown_to_warehouse(map, &mission, &program).is_err());

        let path = map.tag_name(mission.scenario.id).unwrap();
        let mut src = crate::scenario::read(map, s, path).unwrap();
        src.placements.retain(|p| p.block == "controls");
        let prefix = Game::Halo3.prefix();
        let level = Level {
            key: crate::structure::key(prefix, FourCC(*b"scnr"), path),
            bsps: &[],
            fog: None,
            items: &|o| Ok(o.key(prefix)),
            objects: &|o| Ok(o.key(prefix)),
            skies: &|o| Ok(crate::structure::key(prefix, FourCC(*b"sky "), &o.path)),
            sound_scenery: &|_| unreachable!(),
        };
        let mut root = Block::zeroed(ROOT);
        objects::write(
            map,
            s,
            &src,
            &level,
            plan.switch.to_mask,
            Sections {
                members: &plan.switch.members,
                homes: None,
            },
            &mut root,
            &mut Refs::new(),
            &mut Report::default(),
        )
        .unwrap();
        let mut broken = root.clone();
        let fix = broken.fixups.iter_mut().find(|f| f.offset == CONTROLS).unwrap();
        let FixupKind::Block { child, .. } = &mut fix.kind else {
            unreachable!()
        };
        child.put_u16(placement::POSITION_GROUP, u16::MAX);
        assert!(bind(&broken, &plan).is_err());

        let mut n = fade::Syntax::new();
        let mut scripts = Block::zeroed(0);
        let mut globals = Block::zeroed(0);
        let (start, head) = n.typed_call(0, "begin", 4);
        append_scripts(&mut scripts, vec![("mission_floodvoi", 0, start)]).unwrap();
        let mut names = vec![""; plan.dispatch.volume + 1];
        names[plan.dispatch.volume] = VOLUME;
        append(&root, &mut n, &mut scripts, &mut globals, &names, head, &plan).unwrap();
        fade::install(&mut root, n, scripts, globals);
        let scenario = fade::tests::decode(&root);
        let bytes = crate::tests::disc_halo2_executable();
        let exe = xbe::Xbe::parse(&bytes).unwrap();
        let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
        catalog.observe(&scenario).unwrap();
        assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
        assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
        let image = VmImage::from_xbe(&exe, &catalog).unwrap();
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 4096;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings.bind(
            33,
            Box::new(|e, c| {
                assert_eq!(c.arguments[0].short(), 90);
                Ok(Cell::from_bool(e.game_time() >= 10))
            }),
        );
        vm.bindings.bind(259, Box::new(|_, _| Ok(Cell::from_real(0.0))));
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        for t in 0..=70 {
            host.time = t;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if t < 10 {
                assert_eq!(vm.global(0).unwrap().short(), 0);
            }
        }
        assert_eq!(vm.global(0).unwrap().short(), 1);
        assert_eq!(host.log.iter().filter(|c| c.index == 588).count(), 1);
        let checkpoint = vm.export_state().encode();
        vm = Vm::new(&scenario, &catalog, &image);
        vm.import_state(VmState::decode(&checkpoint).unwrap()).unwrap();
        vm.bindings
            .bind(33, Box::new(|_, _| panic!("repeated encounter dispatch")));
        vm.bindings.bind(
            259,
            Box::new(|e, c| {
                assert_eq!(c.arguments[0].0, 0xe564_0000);
                Ok(Cell::from_real(if e.game_time() >= 1800 { 0.25 } else { 0.0 }))
            }),
        );
        for t in 71..=2000 {
            host.time = t;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        }
        let calls: Vec<_> = host
            .log
            .iter()
            .filter(|c| matches!(c.index, 588 | 752 | 553 | 554 | 449 | 474 | 475 | 298 | 555 | 566))
            .collect();
        assert_eq!(
            calls.iter().map(|c| c.index).collect::<Vec<_>>(),
            [588, 752, 553, 554, 449, 474, 475, 298, 553, 555, 449, 566]
        );
        assert!(calls[1].tick >= 1800);
        assert_eq!(calls[1].arguments[0], 1);
        assert_eq!(calls[2].arguments[3], 30);
        assert_eq!(calls[8].arguments[3], 0);
        assert_eq!(calls[10].arguments[0], 0);
        assert_eq!(calls[11].tick - calls[1].tick, 53);
    }
}
