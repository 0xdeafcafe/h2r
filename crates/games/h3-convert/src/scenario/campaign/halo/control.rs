//! The control room runs on the far side of the summit's second commit.
//! The two cinematic handoffs use their gameplay actions only.
use super::super::{
    Converted, invalid,
    opening_threads::{delay, table},
    squads,
};
use super::*;
use crate::scenario::Unmapped;
use fade::Syntax;
use h1_store::key::Game;
use h3_map::campaign::squads::ControlRoom;
use map::{FourCC, TagId};
use std::collections::BTreeSet;
use tags::repo::TagKey;

pub(super) const OBJECTIVES: &str = "obj_halo_set";
const PAST: (&str, u16) = ("tv_boss_past_johnson", 251);
const PROFILE: &str = "post_spark_fight";
const FLAGS: [&str; 2] = ["control_room_player", "exit_run_player"];
const SQUADS: [&str; 2] = ["monitor_boss_squad", "johnson_boss_squad"];
const MACHINES: [&str; 4] = [
    "monitor_boss_device",
    "monitor_boss_idle_device",
    "120_halo_large_door03",
    "control_room_door",
];

pub(super) struct Room {
    actors: [i16; 2],
    machines: [u32; 3],
    equipment: [(TagId, String); 2],
    flags: [[usize; 4]; 2],
    profile: u32,
}

impl Room {
    pub(super) fn bind(
        dst: &mut Converted,
        src: &ControlRoom,
        rows: &squads::Bindings<'_>,
        written: &BTreeSet<TagKey>,
    ) -> Result<Self> {
        let mut machines = [0; 3];
        for (i, index) in [1340, 1342, 1329].into_iter().enumerate() {
            machines[i] = ascent::bind_machine(&mut dst.root, index, MACHINES[i])?;
        }
        let flags = table(&dst.root, 0x1e0, 0x38)?;
        for (prefix, group) in FLAGS.into_iter().zip(src.flags) {
            for (i, index) in group.into_iter().enumerate() {
                let name = format!("{prefix}{i}\0");
                if !flags
                    .chunks_exact(0x38)
                    .nth(index)
                    .is_some_and(|f| f[4..].starts_with(name.as_bytes()))
                {
                    return Err(invalid("missing control room player flag"));
                }
            }
        }
        let profile = table(&dst.root, 0xf8, 0x44)?
            .chunks_exact(0x44)
            .position(|p| p.starts_with(b"post_spark_fight\0"))
            .ok_or_else(|| invalid("missing post_spark_fight profile"))?
            as u32;
        let mut resolve = |path: &str| {
            let key = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"weap"), path);
            if !written.contains(&key) {
                return Err(invalid(format!("control room requires {path}")));
            }
            Ok((dst.refs.id(&key), key.path))
        };
        let equipment = [resolve(&src.equipment[0])?, resolve(&src.equipment[1])?];
        let actor = |i| {
            rows.squads
                .get(&i)
                .copied()
                .ok_or_else(|| invalid("missing control room squad"))
        };
        let actors = [actor(260)?, actor(259)?];
        for why in [
            "control room uses cinematic handoffs without video, dialogue, poses, scripted targeting or player damage effects",
            "the scripted Johnson damage effect uses ai_kill, without the source damage animation",
            "activation ends at the post-fight handoff before the Arbiter branch and escape",
        ] {
            dst.report.unmapped.push(Unmapped {
                key: dst.key.clone(),
                why: why.into(),
                dropped: false,
                count: 1,
            });
        }
        Ok(Self {
            actors,
            machines,
            equipment,
            flags: src.flags,
            profile,
        })
    }

    pub(super) fn emit(
        &self,
        n: &mut Syntax,
        opened: usize,
        door: u32,
        objective_slot: u32,
        names: &[&str],
    ) -> Result<usize> {
        if names.get(PAST.1 as usize) != Some(&PAST.0) {
            return Err(invalid("missing control room approach trigger"));
        }
        let (objectives, start) = n.typed_call(0, "begin", 4);
        let mut tail = delay(n, start, 30);
        for (op, name, value) in [
            (752, "objectives_finish_up_to", 0),
            (751, "objectives_show_up_to", 1),
        ] {
            let (call, arg) = n.typed_call(op, name, 4);
            let value = n.push(8, 8, 9, u32::MAX, value);
            n.link(tail, call);
            n.link(arg, value);
            tail = call;
        }
        let [carrier, idle, large] = self.machines;
        let mut w = Writer {
            n,
            tail: opened,
            room: self,
            machines: [carrier, idle, large, door],
        };
        w.sleep(30);
        w.device(2, 258, 0.);
        w.device(2, 254, 0.);
        w.handoff(0);
        w.tail = fade::wake(w.n, w.tail, OBJECTIVES, objective_slot);
        w.device(3, 258, 0.);
        for (op, name, team, label) in [
            (309, "ai_allegiance", 2, "human"),
            (310, "ai_allegiance_remove", 5, "sentinel"),
        ] {
            let head = w.command(op, name);
            let side = w.literal(head, 45, 45, label, 0xffff_0000 | team);
            w.literal(side, 45, 45, "player", 0xffff_0001);
        }
        for i in 0..2 {
            let head = w.command(48, "object_create_anew");
            w.literal(head, 56, 56, MACHINES[i], self.machines[i]);
        }
        w.place(0);
        let head = w.command(77, "object_set_scale");
        let actor = w.actor(head, 0, 50);
        let scale = w.real(actor, 1.75);
        w.literal(scale, 7, 7, "", 0);
        w.protect(Some(0), true);
        w.protect(None, true);
        for i in 0..2 {
            let head = w.command(74, "objects_attach");
            let parent = w.machine(head, i, 50);
            let marker = w.marker(parent, "attach_marker");
            let child = if i == 0 {
                w.machine(marker, 1, 50)
            } else {
                w.actor(marker, 0, 50)
            };
            w.marker(child, if i == 0 { "" } else { "body" });
        }
        w.place(1);
        w.protect(Some(1), true);
        w.freeze(true);
        w.device(0, 256, 0.8);
        for (op, name, value) in [(15, ">", 0.2), (17, ">=", 0.55), (17, ">=", 0.6)] {
            let head = w.command(21, "sleep_until");
            let test = w.compare(head, op, name, false, value);
            w.poll(test, 0);
        }
        for ticks in [100, 35, 85] {
            w.sleep(ticks)
        }
        w.device(0, 256, 0.9);
        w.approach();
        w.ready();
        w.sleep(15);
        w.protect(Some(1), false);
        w.freeze(false);
        let kill = w.command(295, "ai_kill");
        w.squad(kill, 1);
        let wait = w.command(21, "sleep_until");
        let past = checkpoint::volume_test(w.n, PAST);
        w.n.link(wait, past);
        w.poll(past, 90);
        w.ready();
        w.device(0, 256, 1.);
        // A missing model can return zero. First observe a charged shield
        // on the protected carrier, and again after each authored reset.
        for phase in 0..3 {
            w.shield(true);
            if phase == 0 {
                w.protect(None, false)
            }
            w.shield(false);
            if phase != 2 {
                w.device(1, 254, 1.);
                w.sleep(20);
                w.device(1, 254, 0.);
                let cmd = w.command(107, "object_set_shield");
                let obj = w.machine(cmd, 0, 50);
                w.real(obj, 1.);
            }
        }
        w.sleep(90);
        w.device(1, 254, 1.);
        w.sleep(30);
        w.sleep(1);
        let head = w.command(52, "object_destroy");
        w.machine(head, 0, 50);
        let head = w.command(52, "object_destroy");
        w.actor(head, 0, 50);
        w.sleep(180);
        w.handoff(1);
        w.device(3, 258, 0.);
        Ok(objectives)
    }
}

// A statement joins the outer begin. Expressions link only to the enclosing
// call's argument list, so a resumed sleep never replays an earlier action.
struct Writer<'a> {
    n: &'a mut Syntax,
    tail: usize,
    room: &'a Room,
    machines: [u32; 4],
}

impl Writer<'_> {
    fn call(&mut self, parent: usize, op: u16, name: &str, ty: u16) -> (usize, usize) {
        let (call, head) = self.n.typed_call(op, name, ty);
        self.n.link(parent, call);
        (call, head)
    }
    fn command(&mut self, op: u16, name: &str) -> usize {
        let (call, head) = self.call(self.tail, op, name, 4);
        self.tail = call;
        head
    }
    fn literal(&mut self, parent: usize, op: u16, ty: u16, name: &str, value: u32) -> usize {
        // Numeric literals need no spelling. Every symbol does, even
        // the empty attachment marker used for the root of the child.
        let token = if (4..=8).contains(&op) {
            u32::MAX
        } else {
            self.n.token(name)
        };
        let arg = self.n.push(op, ty, 9, token, value);
        self.n.link(parent, arg);
        arg
    }
    fn real(&mut self, parent: usize, f: f32) -> usize {
        self.literal(parent, 6, 6, "", f.to_bits())
    }
    fn marker(&mut self, parent: usize, name: &str) -> usize {
        let id = self.literal(parent, 11, 11, name, 0);
        if !name.is_empty() {
            self.n.0.string_id((id * 20 + 16) as u32, name);
        }
        id
    }
    fn machine(&mut self, parent: usize, i: usize, ty: u16) -> usize {
        self.literal(parent, 60, ty, MACHINES[i], self.machines[i])
    }
    fn device(&mut self, i: usize, op: u16, f: f32) {
        let name = match op {
            254 => "device_set_power",
            256 => "device_set_position",
            _ => "device_set_position_immediate",
        };
        let head = self.command(op, name);
        let obj = self.machine(head, i, 54);
        self.real(obj, f);
    }
    fn squad(&mut self, parent: usize, i: usize) {
        self.literal(parent, 19, 19, SQUADS[i], self.room.actors[i] as u32);
    }
    fn actor(&mut self, parent: usize, i: usize, ty: u16) -> usize {
        let (obj, head) = self.call(parent, 284, "ai_get_object", ty);
        self.squad(head, i);
        obj
    }
    fn place(&mut self, i: usize) {
        let call = squads::place_count(self.n, self.room.actors[i], SQUADS[i], None);
        self.n.link(self.tail, call);
        self.tail = call;
    }
    fn protect(&mut self, actor: Option<usize>, on: bool) {
        let head = if on {
            self.command(90, "object_cannot_take_damage")
        } else {
            self.command(91, "object_can_take_damage")
        };
        if let Some(i) = actor {
            self.actor(head, i, 31);
        } else {
            self.machine(head, 0, 31);
        }
    }
    fn freeze(&mut self, on: bool) {
        let head = self.command(63, "object_dynamic_simulation_disable");
        let actor = self.actor(head, 1, 50);
        self.literal(actor, 5, 5, "", u32::from(on));
    }
    fn sleep(&mut self, ticks: i16) {
        self.tail = delay(self.n, self.tail, ticks)
    }
    fn poll(&mut self, test: usize, timeout: u32) {
        let period = self.literal(test, 7, 7, "", 1);
        if timeout > 0 {
            self.literal(period, 8, 8, "", timeout);
        }
    }
    fn compare(&mut self, parent: usize, op: u16, name: &str, shield: bool, f: f32) -> usize {
        let (cmp, arg) = self.call(parent, op, name, 5);
        let (get, head) = if shield {
            self.call(arg, 70, "object_get_shield", 6)
        } else {
            self.call(arg, 257, "device_get_position", 6)
        };
        self.machine(head, 0, if shield { 50 } else { 54 });
        self.real(get, f);
        cmp
    }
    fn shield(&mut self, charged: bool) {
        let wait = self.command(21, "sleep_until");
        let test = if charged {
            self.compare(wait, 17, ">=", true, 0.2)
        } else {
            // NoObject is -1. The comparison must not treat it as depleted.
            let (both, head) = self.call(wait, 5, "and", 5);
            let exists = self.compare(head, 17, ">=", true, 0.);
            self.compare(exists, 16, "<", true, 0.2);
            both
        };
        self.poll(test, 0);
    }
    fn player(&mut self, parent: usize, i: u32, ty: u16) -> usize {
        let (player, head) = self.call(parent, 37, "list_get", ty);
        let (list, _) = self.call(head, 28, "players", 31);
        self.literal(list, 7, 7, "", i);
        player
    }
    fn handoff(&mut self, group: usize) {
        for (i, index) in self.room.flags[group].into_iter().enumerate() {
            let head = self.command(2, "if");
            let (present, args) = self.call(head, 15, ">", 5);
            let (count, list) = self.call(args, 38, "list_count", 7);
            self.call(list, 28, "players", 31);
            self.literal(count, 7, 7, "", i as u32);
            let (_, body) = self.call(present, 0, "begin", 4);
            let (teleport, target) = self.call(body, 105, "object_teleport", 4);
            let player = self.player(target, i as u32, 50);
            self.literal(
                player,
                14,
                14,
                &format!("{}{i}", FLAGS[group]),
                index as u32,
            );
            if group == 1 {
                let (_, args) = self.call(teleport, 250, "unit_add_equipment", 4);
                let player = self.player(args, i as u32, 51);
                let profile = self.literal(player, 24, 24, PROFILE, self.room.profile);
                let reset = self.literal(profile, 5, 5, "", 1);
                self.literal(reset, 5, 5, "", 1);
            }
        }
    }
    fn approach(&mut self) {
        let head = self.command(21, "sleep_until");
        let (test, args) = self.call(head, 6, "or", 5);
        let (near, mut tail) = self.call(args, 5, "and", 5);
        for (op, name, f) in [(15, ">", 0.), (16, "<", 2.)] {
            let (cmp, head) = self.call(tail, op, name, 5);
            let (distance, list) = self.call(head, 114, "objects_distance_to_object", 6);
            let (players, _) = self.call(list, 28, "players", 31);
            self.actor(players, 1, 50);
            self.real(distance, f);
            tail = cmp;
        }
        let past = checkpoint::volume_test(self.n, PAST);
        self.n.link(near, past);
        self.poll(test, 0);
    }
    fn ready(&mut self) {
        let head = self.command(21, "sleep_until");
        let (test, mut tail) = self.call(head, 6, "or", 5);
        for (tag, path) in &self.room.equipment {
            for i in 0..4 {
                let (has, args) = self.call(tail, 243, "unit_has_weapon_readied", 5);
                let player = self.player(args, i, 51);
                let item = self.literal(player, 38, 38, path, u32::MAX);
                self.n.0.tag_id((item * 20 + 16) as u32, *tag);
                tail = has;
            }
        }
        let past = checkpoint::volume_test(self.n, PAST);
        self.n.link(tail, past);
        self.poll(test, 180);
    }
}

#[test]
#[ignore = "requires the Xbox scripting catalogue"]
fn disc_control_room_requires_three_real_depletions_and_both_recharges() {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage};
    let room = Room {
        actors: [45, 46],
        machines: [2, 3, 4],
        equipment: [(TagId(1), "first".into()), (TagId(2), "second".into())],
        flags: [[32, 31, 30, 29], [59, 60, 61, 62]],
        profile: 9,
    };
    let mut n = Syntax::new();
    let (begin, head) = n.typed_call(0, "begin", 4);
    let mut volumes = vec![""; 252];
    volumes[251] = PAST.0;
    let objectives = room.emit(&mut n, head, 5, 1, &volumes).unwrap();
    let mut scripts = Block::zeroed(0);
    append_scripts(
        &mut scripts,
        vec![("control", 0, begin), (OBJECTIVES, 1, objectives)],
    )
    .unwrap();
    let mut root = Block::zeroed(0x3e0);
    fade::install(&mut root, n, scripts, Block::zeroed(0));
    let scenario = fade::tests::decode(&root);
    // Two separate readiness waits surround the Johnson sequence.
    // Each checks both profile items for all four player slots.
    let items: Vec<_> = scenario.nodes().iter()
        .filter(|node| node.opcode() == 38 && node.value_type() == 38)
        .map(|node| scenario.string(node.string_offset()).unwrap())
        .collect();
    let gate = ["first", "first", "first", "first", "second", "second", "second", "second"];
    assert_eq!(items, gate.repeat(2));
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 10000;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings
        .bind(38, Box::new(|_, _| Ok(Cell::from_short(2))));
    vm.bindings.bind(
        257,
        Box::new(|e, _| {
            Ok(Cell(if e.game_time() < 100 {
                0
            } else {
                1f32.to_bits()
            }))
        }),
    );
    vm.bindings
        .bind(114, Box::new(|_, _| Ok(Cell((-1f32).to_bits()))));
    vm.bindings.bind(
        33,
        Box::new(|e, call| {
            assert_eq!(call.arguments[0].short(), 251);
            Ok(Cell::from_bool(e.game_time() >= 500))
        }),
    );
    vm.bindings.bind(
        70,
        Box::new(|e, _| {
            let value: f32 = match e.game_time() {
                0..=649 => 0., // absent shield capacity must not count as a hit
                650..=699 => 1.,
                700..=799 => -1., // object disappeared
                800..=899 => 0.2,
                900..=999 => 0.,
                1000..=1099 => 1.,
                1100..=1199 => 0.1,
                1200..=1299 => 1.,
                _ => 0.,
            };
            Ok(Cell(value.to_bits()))
        }),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=1660 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        match tick {
            499 => {
                assert_eq!(host.counts.get(&290), Some(&2));
                assert_eq!(host.counts.get(&751), Some(&1));
                assert_eq!(host.counts.get(&752), Some(&1));
                assert!(!host.counts.contains_key(&295));
            }
            649 | 799 | 899 => assert!(!host.counts.contains_key(&107)),
            999 | 1099 => assert_eq!(host.counts.get(&107), Some(&1)),
            1199 | 1299 => {
                assert_eq!(host.counts.get(&107), Some(&2));
                assert!(!host.counts.contains_key(&52));
                assert!(!host.counts.contains_key(&250));
            }
            _ => {}
        }
    }
    assert_eq!(host.counts.get(&52), Some(&2));
    assert_eq!(host.counts.get(&250), Some(&2));
    let flags: Vec<_> = host
        .log
        .iter()
        .filter(|call| call.index == 105)
        .map(|call| call.arguments[1])
        .collect();
    assert_eq!(flags, [32, 31, 59, 60]);
}
